use std::collections::BTreeMap;
use std::fmt::Write as _;

use percent_encoding::{AsciiSet, CONTROLS, utf8_percent_encode};

use super::base::short;
use super::pack::Category;
use super::report::{
    BaseReport, Finding, MARKER, Report, capitalized, counts, grouped, severity_word,
};
use crate::diagnostic::Severity;
use crate::style::plural;

const PATH: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'"')
    .add(b'#')
    .add(b'%')
    .add(b'<')
    .add(b'>')
    .add(b'?')
    .add(b'`')
    .add(b'{')
    .add(b'}');

pub(crate) const GATE_RULE: &str =
    "With a base, the gate counts only new findings, and --min-score checks this PR's score.";

#[derive(Debug, Clone, Default)]
pub(crate) struct Links {
    pub(crate) blob: Option<String>,
    pub(crate) prefix: String,
    pub(crate) more: Option<String>,
    pub(crate) cap: Option<usize>,
}

fn plain(text: &str) -> String {
    text.replace('\n', " ")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('@', "@\u{2060}")
}

fn location(finding: &Finding, links: &Links) -> String {
    let text = format!("`{}:{}`", plain(&finding.path), finding.line);
    links.blob.as_ref().map_or_else(
        || text.clone(),
        |blob| {
            let path = format!("{}{}", links.prefix, finding.path);
            format!(
                "[{text}]({blob}/{}#L{})",
                utf8_percent_encode(&path, PATH),
                finding.line
            )
        },
    )
}

fn line(finding: &Finding, links: &Links) -> String {
    format!(
        "- {} **{}** `{}`: {}",
        location(finding, links),
        severity_word(finding.severity),
        finding.rule,
        plain(&finding.message)
    )
}

pub(crate) fn new_counts(errors: usize, warnings: usize) -> String {
    match (errors, warnings) {
        (0, 0) => "no new findings".to_owned(),
        (errors, 0) => plural(errors, "new error"),
        (0, warnings) => plural(warnings, "new warning"),
        (errors, warnings) => format!(
            "{}, {}",
            plural(errors, "new error"),
            plural(warnings, "new warning")
        ),
    }
}

pub(crate) fn delta(base: &BaseReport) -> String {
    let at = format!("{} @ {}", base.name, short(&base.sha));
    match base.delta {
        Some(0) => format!("no change against {at}"),
        Some(change) => format!("{change:+} against {at}"),
        None => format!("not comparable with {at}"),
    }
}

fn new_findings(report: &Report) -> Vec<&Finding> {
    report
        .findings
        .iter()
        .filter(|finding| finding.status == "new")
        .collect()
}

fn table(out: &mut String, report: &Report, base: &BaseReport, new: &[&Finding]) {
    let Some(project) = report.project() else {
        return;
    };
    let mut added: BTreeMap<Category, usize> = BTreeMap::new();
    for finding in new {
        *added.entry(finding.category).or_default() += 1;
    }
    _ = writeln!(
        out,
        "| Category | {} | This PR | Change | New findings |",
        plain(&base.name)
    );
    _ = writeln!(out, "| --- | ---: | ---: | ---: | ---: |");
    for (category, score) in &project.categories {
        let before = base.categories.get(category).copied();
        let change = before
            .map(|before| i16::from(score.score) - i16::from(before))
            .filter(|change| *change != 0)
            .map_or_else(String::new, |change| format!("{change:+}"));
        _ = writeln!(
            out,
            "| {} | {} | {} | {change} | {} |",
            category.title(),
            before.map_or_else(String::new, |score| score.to_string()),
            score.score,
            added.get(category).copied().unwrap_or_default()
        );
    }
    _ = writeln!(out);
}

fn findings(out: &mut String, new: &[&Finding], links: &Links) -> usize {
    let cap = links.cap.unwrap_or(usize::MAX);
    let mut shown = 0;
    let errors: Vec<&Finding> = new
        .iter()
        .copied()
        .filter(|f| f.severity == Severity::Error)
        .collect();
    let warnings: Vec<Finding> = new
        .iter()
        .filter(|f| f.severity != Severity::Error)
        .map(|f| (*f).clone())
        .collect();
    if !errors.is_empty() {
        _ = writeln!(out, "### New errors\n");
        for finding in errors.iter().take(cap) {
            _ = writeln!(out, "{}", line(finding, links));
            shown += 1;
        }
        _ = writeln!(out);
    }
    if !warnings.is_empty() && shown < cap {
        _ = writeln!(
            out,
            "<details><summary>{}</summary>\n",
            plural(warnings.len(), "new warning")
        );
        for files in grouped(&warnings).into_values() {
            for finding in files.into_values().flatten() {
                if shown < cap {
                    _ = writeln!(out, "{}", line(finding, links));
                    shown += 1;
                }
            }
        }
        _ = writeln!(out, "\n</details>\n");
    }
    shown
}

pub(crate) fn render(report: &Report, base: &BaseReport, links: &Links) -> String {
    let mut out = String::new();
    _ = writeln!(out, "{MARKER}");
    _ = writeln!(
        out,
        "## rasp doctor: {}/100 {} ({})\n",
        report.score,
        report.label,
        delta(base)
    );
    if let Some(note) = &base.note {
        _ = writeln!(out, "_{}_\n", capitalized(&plain(note)));
    }
    if let Some(note) = report.partial_note() {
        _ = writeln!(out, "**{}**\n", capitalized(&note));
    }
    let new = new_findings(report);
    let fixed = report.summary.fixed;
    let gate = &report.summary.gate;
    if new.is_empty() {
        let mut text = "No new findings.".to_owned();
        if fixed > 0 {
            _ = write!(text, " {} fixed by this PR.", plural(fixed, "finding"));
        }
        _ = writeln!(out, "{text}");
        if !gate.passed {
            _ = writeln!(out, "\nGate failed: {}.", gate.reasons.join("; "));
        }
        return out;
    }
    table(&mut out, report, base, &new);
    if let Some(category) = report.project().and_then(|project| project.capped_by) {
        _ = writeln!(
            out,
            "The score is capped by {} errors.\n",
            category.title().to_lowercase()
        );
    }
    let shown = findings(&mut out, &new, links);
    let hidden = new.len().saturating_sub(shown);
    if hidden > 0 {
        let more = plural(hidden, "more new finding");
        match &links.more {
            Some(url) => _ = writeln!(out, "And {more} in the [job summary]({url}).\n"),
            None => _ = writeln!(out, "And {more}.\n"),
        }
    }
    if fixed > 0 {
        _ = writeln!(out, "{} fixed by this PR.\n", plural(fixed, "finding"));
    }
    if gate.passed {
        _ = writeln!(out, "The gate passed. {GATE_RULE}");
    } else {
        _ = writeln!(out, "Gate failed: {}. {GATE_RULE}", gate.reasons.join("; "));
    }
    out
}

pub(crate) fn check_title(report: &Report) -> String {
    let Some(base) = &report.base else {
        return format!(
            "Health {}/100, {}",
            report.score,
            counts(report.summary.errors, report.summary.warnings)
        );
    };
    let change = match base.delta {
        Some(0) => String::new(),
        Some(change) => format!(" ({change:+})"),
        None => " (not comparable)".to_owned(),
    };
    let new = new_counts(report.summary.new_errors, report.summary.new_warnings);
    format!(
        "Health {}/100{change}, {new}; the gate counts new findings and this PR's score",
        report.score
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doctor::report::{Gate, ProjectScore, Summary};
    use crate::doctor::score::CategoryScore;

    fn finding(severity: Severity, path: &str, line: usize, status: &'static str) -> Finding {
        Finding {
            rule: "eslint/no-debugger".to_owned(),
            category: Category::Correctness,
            severity,
            path: path.to_owned(),
            line,
            column: 1,
            end_line: line,
            end_column: 2,
            message: "Unexpected <b>debugger</b> for @someone".to_owned(),
            fingerprint: format!("{path}{line}"),
            status,
            fixable: false,
            suggestion: None,
            docs: None,
            source: None,
            pack: None,
        }
    }

    fn report(findings: Vec<Finding>, fixed: usize, delta: Option<i16>) -> Report {
        let new_errors = findings
            .iter()
            .filter(|f| f.status == "new" && f.severity == Severity::Error)
            .count();
        Report {
            schema_version: 1,
            score_version: 1,
            preset_version: String::new(),
            root: "/work".to_owned(),
            name: "shop".to_owned(),
            scope: "full",
            base: Some(BaseReport {
                name: "main".to_owned(),
                sha: "0123456789abcdef".to_owned(),
                score: 90,
                label: "Great",
                delta,
                categories: [(Category::Correctness, 95)].into(),
                note: None,
            }),
            packs: Vec::new(),
            engines: Vec::new(),
            projects: vec![ProjectScore {
                path: ".".to_owned(),
                score: 88,
                label: "Good",
                capped_by: None,
                categories: [(
                    Category::Correctness,
                    CategoryScore {
                        score: 91,
                        errors: 1,
                        warnings: 0,
                    },
                )]
                .into(),
                kloc: 1.0,
            }],
            score: 88,
            label: "Good",
            partial: false,
            findings,
            fixed: Vec::new(),
            summary: Summary {
                errors: 0,
                warnings: 0,
                new_errors,
                new_warnings: 0,
                fixed,
                files: 1,
                rules_off: Vec::new(),
                unsupported: Vec::new(),
                gate: Gate {
                    passed: new_errors == 0,
                    reasons: if new_errors == 0 {
                        Vec::new()
                    } else {
                        vec![plural(new_errors, "new error")]
                    },
                },
            },
        }
    }

    #[test]
    fn a_clean_pr_gets_the_score_line_the_delta_and_no_new_findings() {
        let clean = report(
            vec![finding(Severity::Error, "a.js", 1, "existing")],
            2,
            Some(3),
        );
        let body = render(&clean, clean.base.as_ref().unwrap(), &Links::default());
        assert_eq!(
            body,
            "<!-- rasp-doctor -->\n## rasp doctor: 88/100 Good (+3 against main @ 0123456)\n\nNo new findings. 2 findings fixed by this PR.\n"
        );
    }

    #[test]
    fn new_findings_are_linked_escaped_and_capped() {
        let findings = (1..=4)
            .map(|line| finding(Severity::Error, "src/my cart.js", line, "new"))
            .chain([finding(Severity::Error, "old.js", 9, "existing")])
            .collect();
        let report = report(findings, 1, Some(-2));
        let links = Links {
            blob: Some("https://github.com/acme/shop/blob/abc".to_owned()),
            prefix: "web/".to_owned(),
            more: Some("https://github.com/acme/shop/actions/runs/7".to_owned()),
            cap: Some(3),
        };
        let body = render(&report, report.base.as_ref().unwrap(), &links);
        assert!(body.contains("(-2 against main @ 0123456)"), "{body}");
        assert!(
            body.contains("| Correctness | 95 | 91 | -4 | 4 |"),
            "{body}"
        );
        assert!(body.contains("- [`src/my cart.js:1`](https://github.com/acme/shop/blob/abc/web/src/my%20cart.js#L1) **error** `eslint/no-debugger`: Unexpected &lt;b&gt;debugger&lt;/b&gt; for @\u{2060}someone"), "{body}");
        assert!(!body.contains("old.js"), "{body}");
        assert!(body.contains("And 1 more new finding in the [job summary](https://github.com/acme/shop/actions/runs/7)."), "{body}");
        assert!(body.contains("1 finding fixed by this PR."), "{body}");
        assert!(body.contains("Gate failed: 4 new errors."), "{body}");
        assert_eq!(
            check_title(&report),
            "Health 88/100 (-2), 4 new errors; the gate counts new findings and this PR's score"
        );
    }
}
