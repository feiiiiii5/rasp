use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Context as _, Result, bail};
use serde::{Deserialize, Serialize};

use super::config::{Budgets, CATEGORIES, FormFactor, METRICS, Regression};
use super::lighthouse::Measurement;
use super::static_audit::human_bytes;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct TargetResult {
    pub(crate) target: String,
    pub(crate) url: String,
    pub(crate) form_factor: FormFactor,
    pub(crate) runs: usize,
    pub(crate) median: Measurement,
    #[serde(default)]
    pub(crate) warnings: Vec<String>,
}

impl TargetResult {
    pub(crate) fn key(&self) -> String {
        format!("{} [{}]", self.target, self.form_factor.name())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum FindingKind {
    Budget,
    Regression,
    Unmeasured,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Finding {
    pub(crate) kind: FindingKind,
    pub(crate) target: String,
    pub(crate) form_factor: FormFactor,
    pub(crate) key: String,
    pub(crate) actual: Option<f64>,
    pub(crate) limit: f64,
    pub(crate) message: String,
}

impl Finding {
    pub(crate) const fn fails(&self) -> bool {
        !matches!(self.kind, FindingKind::Unmeasured)
    }
}

pub(crate) fn metric_label(key: &str) -> &'static str {
    match key {
        "lcp" => "LCP",
        "cls" => "CLS",
        "inp" => "INP",
        "tbt" => "TBT",
        "fcp" => "FCP",
        "si" => "Speed Index",
        "performance" => "performance",
        "accessibility" => "accessibility",
        "best-practices" => "best practices",
        "seo" => "SEO",
        _ => "value",
    }
}

pub(crate) fn format_metric(key: &str, value: f64) -> String {
    if key == "cls" {
        format!("{value:.3}")
    } else {
        format!("{value:.0} ms")
    }
}

pub(crate) fn format_score(value: f64) -> String {
    format!("{:.0}", value * 100.0)
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "byte counts are positive and small"
)]
fn bytes(value: f64) -> String {
    human_bytes(value.round() as u64)
}

pub(crate) fn check_budgets(result: &TargetResult, budgets: &Budgets) -> Vec<Finding> {
    let budgets = budgets.for_form_factor(result.form_factor);
    let mut found = Vec::new();
    let mut push = |kind, key: String, actual: Option<f64>, limit: f64, message: String| {
        found.push(Finding {
            kind,
            target: result.target.clone(),
            form_factor: result.form_factor,
            key,
            actual,
            limit,
            message,
        });
    };
    for category in CATEGORIES {
        let Some(limit) = budgets.category(category) else {
            continue;
        };
        match result.median.scores.get(category) {
            Some(&score) if score + 1e-9 < limit => push(
                FindingKind::Budget,
                category.to_owned(),
                Some(score),
                limit,
                format!(
                    "{} score {} is below the budget {}",
                    metric_label(category),
                    format_score(score),
                    format_score(limit)
                ),
            ),
            Some(_) => {}
            None => push(
                FindingKind::Unmeasured,
                category.to_owned(),
                None,
                limit,
                format!("Lighthouse reported no {} score", metric_label(category)),
            ),
        }
    }
    for metric in METRICS {
        let Some(limit) = budgets.metric(metric) else {
            continue;
        };
        match result.median.metrics.get(metric) {
            Some(&value) if value > limit => push(
                FindingKind::Budget,
                metric.to_owned(),
                Some(value),
                limit,
                format!(
                    "{} {} is over the budget {}",
                    metric_label(metric),
                    format_metric(metric, value),
                    format_metric(metric, limit)
                ),
            ),
            Some(_) => {}
            None => push(
                FindingKind::Unmeasured,
                metric.to_owned(),
                None,
                limit,
                format!(
                    "{} was not measured in a lab navigation; use TBT as its lab proxy",
                    metric_label(metric)
                ),
            ),
        }
    }
    for (kind, budget) in &budgets.resources {
        let measured = result
            .median
            .resources
            .get(kind)
            .copied()
            .unwrap_or_default();
        if let Some(limit) = budget.size {
            #[expect(clippy::cast_precision_loss, reason = "byte budgets are small")]
            let limit = limit.0 as f64;
            if measured.size > limit {
                push(
                    FindingKind::Budget,
                    format!("{kind}.size"),
                    Some(measured.size),
                    limit,
                    format!(
                        "{kind} transfer size {} is over the budget {}",
                        bytes(measured.size),
                        bytes(limit)
                    ),
                );
            }
        }
        if let Some(limit) = budget.count {
            #[expect(clippy::cast_precision_loss, reason = "request budgets are small")]
            let limit = limit as f64;
            if measured.count > limit {
                push(
                    FindingKind::Budget,
                    format!("{kind}.count"),
                    Some(measured.count),
                    limit,
                    format!(
                        "{kind} requests {} are over the budget {}",
                        measured.count, limit
                    ),
                );
            }
        }
    }
    found
}

fn metric_floor(key: &str) -> f64 {
    if key == "cls" { 0.01 } else { 50.0 }
}

pub(crate) fn check_regressions(
    result: &TargetResult,
    baseline: &Measurement,
    regression: Regression,
) -> Vec<Finding> {
    let mut found = Vec::new();
    let mut push = |key: String, actual: f64, limit: f64, message: String| {
        found.push(Finding {
            kind: FindingKind::Regression,
            target: result.target.clone(),
            form_factor: result.form_factor,
            key,
            actual: Some(actual),
            limit,
            message,
        });
    };
    for (category, &before) in &baseline.scores {
        if let Some(&now) = result.median.scores.get(category)
            && before - now > regression.score + 1e-9
        {
            push(
                category.clone(),
                now,
                before,
                format!(
                    "{} score dropped from {} to {}",
                    metric_label(category),
                    format_score(before),
                    format_score(now)
                ),
            );
        }
    }
    for (metric, &before) in &baseline.metrics {
        if let Some(&now) = result.median.metrics.get(metric) {
            let growth = now - before;
            if growth > metric_floor(metric) && growth > before * regression.metric {
                push(
                    metric.clone(),
                    now,
                    before,
                    format!(
                        "{} regressed from {} to {}",
                        metric_label(metric),
                        format_metric(metric, before),
                        format_metric(metric, now)
                    ),
                );
            }
        }
    }
    for (kind, before) in &baseline.resources {
        if let Some(now) = result.median.resources.get(kind) {
            let growth = now.size - before.size;
            if growth > 1024.0 && growth > before.size * regression.metric {
                push(
                    format!("{kind}.size"),
                    now.size,
                    before.size,
                    format!(
                        "{kind} transfer size grew from {} to {}",
                        bytes(before.size),
                        bytes(now.size)
                    ),
                );
            }
        }
    }
    found
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Baseline {
    pub(crate) version: u32,
    pub(crate) entries: BTreeMap<String, Measurement>,
}

impl Baseline {
    pub(crate) fn load(path: &Path) -> Result<Option<Self>> {
        let text = match crate::engine::read_text(path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => {
                return Err(error).with_context(|| format!("cannot read {}", path.display()));
            }
        };
        let baseline: Self = serde_json::from_str(&text).with_context(|| {
            format!(
                "{} is not a rasp audit baseline; delete it and rerun with --update-baseline",
                path.display()
            )
        })?;
        if baseline.version != 1 {
            bail!(
                "{} has baseline version {}, expected 1; rerun with --update-baseline",
                path.display(),
                baseline.version
            );
        }
        Ok(Some(baseline))
    }

    pub(crate) fn from_results(results: &[TargetResult]) -> Self {
        Self {
            version: 1,
            entries: results
                .iter()
                .map(|result| (result.key(), result.median.clone()))
                .collect(),
        }
    }

    pub(crate) fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut text = serde_json::to_string_pretty(self)?;
        text.push('\n');
        crate::write::replace(path, text)
            .with_context(|| format!("cannot write {}", path.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::{Baseline, FindingKind, TargetResult, check_budgets, check_regressions};
    use crate::audit::config::{AuditConfig, FormFactor, Regression};
    use crate::audit::lighthouse::{Measurement, Resource};

    fn result(score: f64, lcp: f64, script: f64) -> TargetResult {
        let mut median = Measurement::default();
        _ = median.scores.insert("performance".to_owned(), score);
        _ = median.metrics.insert("lcp".to_owned(), lcp);
        _ = median.metrics.insert("cls".to_owned(), 0.01);
        _ = median.resources.insert(
            "script".to_owned(),
            Resource {
                size: script,
                count: 4.0,
            },
        );
        TargetResult {
            target: "/".to_owned(),
            url: "http://127.0.0.1/".to_owned(),
            form_factor: FormFactor::Mobile,
            runs: 3,
            median,
            warnings: Vec::new(),
        }
    }

    #[test]
    fn budgets_flag_scores_metrics_and_resources() {
        let config: AuditConfig = toml::from_str(
            "[web.budgets]\nperformance = 0.9\nlcp = 2500\ncls = 0.1\ninp = 200\n[web.budgets.resources]\nscript = { size = \"10 KB\", count = 3 }\n",
        )
        .unwrap();
        let found = check_budgets(&result(0.85, 3000.0, 20_000.0), &config.web.budgets);
        let keys: Vec<(&str, FindingKind)> =
            found.iter().map(|f| (f.key.as_str(), f.kind)).collect();
        assert_eq!(
            keys,
            vec![
                ("performance", FindingKind::Budget),
                ("lcp", FindingKind::Budget),
                ("inp", FindingKind::Unmeasured),
                ("script.size", FindingKind::Budget),
                ("script.count", FindingKind::Budget),
            ],
            "{found:#?}"
        );
        assert!(
            found[0].message.contains("85 is below the budget 90"),
            "{}",
            found[0].message
        );
        assert!(
            check_budgets(
                &result(0.95, 1000.0, 100.0),
                &AuditConfig::default().web.budgets
            )
            .is_empty(),
            "none"
        );
    }

    #[test]
    fn regressions_need_both_relative_and_absolute_growth() {
        let before = result(0.95, 2000.0, 10_000.0).median;
        let worse = result(0.88, 2400.0, 20_000.0);
        let found = check_regressions(&worse, &before, Regression::default());
        let keys: Vec<&str> = found.iter().map(|f| f.key.as_str()).collect();
        assert_eq!(
            keys,
            vec!["performance", "lcp", "script.size"],
            "{found:#?}"
        );
        let noise = result(0.93, 2100.0, 10_500.0);
        assert!(
            check_regressions(&noise, &before, Regression::default()).is_empty(),
            "noise"
        );
    }

    #[test]
    fn baseline_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested/baseline.json");
        assert!(Baseline::load(&path).unwrap().is_none(), "missing");
        let baseline = Baseline::from_results(&[result(0.9, 1.0, 1.0)]);
        baseline.save(&path).unwrap();
        let loaded = Baseline::load(&path).unwrap().unwrap();
        assert_eq!(loaded, baseline, "same");
        assert!(loaded.entries.contains_key("/ [mobile]"), "key");
    }
}
