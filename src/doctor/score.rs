use std::collections::BTreeMap;

use serde::Serialize;

use super::merge::ScoreParams;
use super::pack::Category;
use crate::diagnostic::Severity;

#[derive(Debug, Clone, Copy)]
pub(crate) struct Counted<'a> {
    pub(crate) rule: &'a str,
    pub(crate) category: Category,
    pub(crate) severity: Severity,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CategoryScore {
    pub(crate) score: u8,
    pub(crate) errors: usize,
    pub(crate) warnings: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Scored {
    pub(crate) score: u8,
    pub(crate) label: &'static str,
    pub(crate) penalty: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) capped_by: Option<Category>,
    pub(crate) categories: BTreeMap<Category, CategoryScore>,
}

pub(crate) const fn label(score: u8) -> &'static str {
    match score {
        90.. => "Great",
        75..=89 => "Good",
        50..=74 => "Needs work",
        _ => "Critical",
    }
}

fn penalty<'a>(findings: impl Iterator<Item = &'a Counted<'a>>, params: &ScoreParams) -> f64 {
    let mut groups: BTreeMap<(&str, Severity), (Category, usize)> = BTreeMap::new();
    for finding in findings {
        let entry = groups
            .entry((finding.rule, finding.severity))
            .or_insert((finding.category, 0));
        entry.1 += 1;
    }
    groups
        .iter()
        .map(|((_, severity), (category, count))| {
            let weight = match severity {
                Severity::Error => params.error,
                Severity::Warn => params.warn,
                Severity::Off => 0.0,
            };
            #[expect(
                clippy::cast_precision_loss,
                reason = "finding counts are far below 2^52"
            )]
            let count = *count as f64;
            weight * params.weight(*category) * (1.0 + count.ln())
        })
        .sum()
}

fn to_score(penalty: f64, params: &ScoreParams, kloc: f64) -> u8 {
    let size = kloc.sqrt().max(1.0);
    let raw = (100.0 * (-penalty / (params.k * size)).exp()).round();
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "the value is clamped to 0..=100 first"
    )]
    let score = raw.clamp(0.0, 100.0) as u8;
    score
}

pub(crate) fn score(findings: &[Counted<'_>], params: &ScoreParams, kloc: f64) -> Scored {
    let total = penalty(findings.iter(), params);
    let mut value = to_score(total, params, kloc);
    let mut capped_by = None;
    for (category, cap) in &params.caps {
        let has_error = findings
            .iter()
            .any(|f| f.category == *category && f.severity == Severity::Error);
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "the cap is clamped to 0..=100 first"
        )]
        let cap = cap.clamp(0.0, 100.0).round() as u8;
        if has_error && cap < value {
            value = cap;
            capped_by = Some(*category);
        }
    }
    let categories = Category::ALL
        .into_iter()
        .map(|category| {
            let within = || findings.iter().filter(move |f| f.category == category);
            let score = to_score(penalty(within(), params), params, kloc);
            (
                category,
                CategoryScore {
                    score,
                    errors: within().filter(|f| f.severity == Severity::Error).count(),
                    warnings: within().filter(|f| f.severity == Severity::Warn).count(),
                },
            )
        })
        .collect();
    Scored {
        score: value,
        label: label(value),
        penalty: (total * 100.0).round() / 100.0,
        capped_by,
        categories,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params() -> ScoreParams {
        let mut params = ScoreParams::default();
        for (category, weight) in [
            (Category::Security, 3.0),
            (Category::Correctness, 2.0),
            (Category::StateEffects, 2.0),
            (Category::Accessibility, 1.5),
            (Category::Performance, 1.5),
            (Category::DeadCode, 0.5),
        ] {
            _ = params.weights.insert(category, weight);
        }
        _ = params.caps.insert(Category::Security, 59.0);
        _ = params.caps.insert(Category::Correctness, 89.0);
        params
    }

    fn many(
        rule: &'static str,
        category: Category,
        severity: Severity,
        n: usize,
    ) -> Vec<Counted<'static>> {
        vec![
            Counted {
                rule,
                category,
                severity
            };
            n
        ]
    }

    #[test]
    fn the_worked_example_from_the_spec_scores_83_and_caps_to_59() {
        let mut findings = many("secrets", Category::Security, Severity::Error, 3);
        findings.extend(many(
            "react-hooks/exhaustive-deps",
            Category::StateEffects,
            Severity::Warn,
            12,
        ));
        findings.extend(many(
            "react/no-array-index-key",
            Category::Performance,
            Severity::Warn,
            40,
        ));
        findings.extend(many("unused-file", Category::DeadCode, Severity::Warn, 1));
        let scored = score(&findings, &params(), 20.0);
        assert!((scored.penalty - 33.39).abs() < 0.01, "{}", scored.penalty);
        assert_eq!(scored.score, 59);
        assert_eq!(scored.capped_by, Some(Category::Security));
        assert_eq!(scored.label, "Needs work");
        let without_security: Vec<_> = findings
            .into_iter()
            .filter(|f| f.category != Category::Security)
            .collect();
        let fixed = score(&without_security, &params(), 20.0);
        assert_eq!(fixed.score, 92);
        assert_eq!(fixed.capped_by, None);
    }

    #[test]
    fn a_clean_project_scores_100_and_small_projects_get_no_size_bonus() {
        assert_eq!(score(&[], &params(), 0.2).score, 100);
        let one = many(
            "eslint/no-debugger",
            Category::Correctness,
            Severity::Warn,
            1,
        );
        assert_eq!(
            score(&one, &params(), 0.2).score,
            score(&one, &params(), 1.0).score
        );
    }

    #[test]
    fn labels_follow_the_bands() {
        assert_eq!(label(100), "Great");
        assert_eq!(label(90), "Great");
        assert_eq!(label(89), "Good");
        assert_eq!(label(75), "Good");
        assert_eq!(label(74), "Needs work");
        assert_eq!(label(50), "Needs work");
        assert_eq!(label(49), "Critical");
    }
}
