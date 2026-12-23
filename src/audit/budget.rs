use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Context as _, Result, bail};
use serde::{Deserialize, Serialize};

use super::config::{Budgets, CATEGORIES, FormFactor, METRICS, Regression, Scope, WebConfig};
use super::lighthouse::{Measurement, median};
use super::pages::PathGlobs;
use super::problem::Problem;
use super::static_audit::human_bytes;

pub(crate) const ALL_PAGES: &str = "all pages";

#[derive(Debug, Clone, Copy)]
pub(crate) struct Subject<'a> {
    pub(crate) scope: Scope,
    pub(crate) target: &'a str,
    pub(crate) form_factor: FormFactor,
    pub(crate) median: &'a Measurement,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Aggregate {
    pub(crate) scope: Scope,
    pub(crate) target: String,
    pub(crate) form_factor: FormFactor,
    pub(crate) pages: usize,
    pub(crate) median: Measurement,
}

impl Aggregate {
    pub(crate) fn key(&self) -> String {
        result_key(&self.target, self.form_factor)
    }

    pub(crate) fn subject(&self) -> Subject<'_> {
        Subject {
            scope: self.scope,
            target: &self.target,
            form_factor: self.form_factor,
            median: &self.median,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct TargetResult {
    pub(crate) target: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) name: Option<String>,
    #[serde(default)]
    pub(crate) path: String,
    #[serde(default)]
    pub(crate) group: String,
    pub(crate) url: String,
    pub(crate) form_factor: FormFactor,
    pub(crate) runs: usize,
    pub(crate) median: Measurement,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) moved: Option<String>,
    #[serde(default)]
    pub(crate) warnings: Vec<String>,
    #[serde(default)]
    pub(crate) problems: Vec<Problem>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) measured_again: Option<MeasuredAgain>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct MeasuredAgain {
    pub(crate) because: Vec<String>,
    pub(crate) measurements: [Measurement; 2],
}

pub(crate) fn result_key(target: &str, form_factor: FormFactor) -> String {
    format!("{target} [{}]", form_factor.name())
}

impl TargetResult {
    pub(crate) fn subject(&self) -> Subject<'_> {
        Subject {
            scope: Scope::Page,
            target: &self.target,
            form_factor: self.form_factor,
            median: &self.median,
        }
    }

    pub(crate) fn score(&self, category: &str) -> Option<f64> {
        self.median.scores.get(category).copied()
    }

    pub(crate) fn badness(&self) -> (f64, f64) {
        let scores = CATEGORIES.iter().filter_map(|name| self.score(name));
        (scores.clone().fold(1.0, f64::min), scores.sum())
    }

    pub(crate) fn key(&self) -> String {
        result_key(&self.target, self.form_factor)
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
    #[serde(default)]
    pub(crate) scope: Scope,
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

fn aggregate(
    scope: Scope,
    target: &str,
    members: &[&TargetResult],
    least: usize,
) -> Vec<Aggregate> {
    [FormFactor::Mobile, FormFactor::Desktop]
        .into_iter()
        .filter_map(|form_factor| {
            let medians: Vec<Measurement> = members
                .iter()
                .filter(|result| result.form_factor == form_factor)
                .map(|result| result.median.clone())
                .collect();
            (medians.len() >= least).then(|| Aggregate {
                scope,
                target: target.to_owned(),
                form_factor,
                pages: medians.len(),
                median: median(&medians),
            })
        })
        .collect()
}

pub(crate) fn aggregates(results: &[TargetResult], web: &WebConfig) -> Result<Vec<Aggregate>> {
    let levels = &web.regression.levels;
    let least = |scope: Scope, budgeted: bool| {
        if budgeted || (levels.contains(&scope) && !levels.contains(&Scope::Page)) {
            1
        } else {
            2
        }
    };
    let mut groups: BTreeMap<&str, Vec<&TargetResult>> = BTreeMap::new();
    for result in results.iter().filter(|result| !result.group.is_empty()) {
        groups.entry(&result.group).or_default().push(result);
    }
    for pattern in web.group_budgets.keys() {
        let globs = PathGlobs::new([pattern], "group-budgets")?;
        let members = results
            .iter()
            .filter(|result| globs.matches(&result.path))
            .collect();
        drop(groups.insert(pattern, members));
    }
    let mut all: Vec<Aggregate> = groups
        .into_iter()
        .flat_map(|(name, members)| {
            let least = least(Scope::Group, web.group_budgets.contains_key(name));
            aggregate(Scope::Group, name, &members, least)
        })
        .collect();
    let everything: Vec<&TargetResult> = results.iter().collect();
    let least = least(Scope::Site, web.site_budgets != Budgets::default());
    all.extend(aggregate(Scope::Site, ALL_PAGES, &everything, least));
    Ok(all)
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
    let points = format!("{:.1}", value * 100.0);
    points
        .strip_suffix(".0")
        .map_or_else(|| points.clone(), str::to_owned)
}

pub(crate) fn format_value(measurement: &Measurement, key: &str) -> String {
    let score = measurement.scores.get(key).copied().map(format_score);
    let metric = || Some(format_metric(key, *measurement.metrics.get(key)?));
    score
        .or_else(metric)
        .unwrap_or_else(|| "no value".to_owned())
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "byte counts are positive and small"
)]
fn bytes(value: f64) -> String {
    human_bytes(value.round() as u64)
}

pub(crate) fn check_budgets(result: Subject<'_>, budgets: &Budgets) -> Vec<Finding> {
    let budgets = budgets.for_form_factor(result.form_factor);
    let mut found = Vec::new();
    let mut push = |kind, key: String, actual: Option<f64>, limit: f64, message: String| {
        found.push(Finding {
            kind,
            scope: result.scope,
            target: result.target.to_owned(),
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
                FindingKind::Budget,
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
                    "{} was not measured{}",
                    metric_label(metric),
                    if metric == "inp" {
                        " in a lab navigation; use TBT as its lab proxy"
                    } else {
                        ""
                    }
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
    result: Subject<'_>,
    baseline: &Measurement,
    regression: &Regression,
) -> Vec<Finding> {
    let mut found = Vec::new();
    let mut push = |key: String, actual: f64, limit: f64, message: String| {
        found.push(Finding {
            kind: FindingKind::Regression,
            scope: result.scope,
            target: result.target.to_owned(),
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
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) groups: BTreeMap<String, Measurement>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) site: BTreeMap<String, Measurement>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) problems: Option<BTreeMap<String, usize>>,
}

impl Baseline {
    pub(crate) fn before(&self, scope: Scope, key: &str) -> Option<&Measurement> {
        match scope {
            Scope::Page => &self.entries,
            Scope::Group => &self.groups,
            Scope::Site => &self.site,
        }
        .get(key)
    }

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

    pub(crate) fn new(
        results: &[TargetResult],
        aggregates: &[Aggregate],
        problems: BTreeMap<String, usize>,
    ) -> Self {
        let level = |scope: Scope| {
            aggregates
                .iter()
                .filter(|level| level.scope == scope)
                .map(|level| (level.key(), level.median.clone()))
                .collect()
        };
        Self {
            version: 1,
            entries: results
                .iter()
                .map(|result| (result.key(), result.median.clone()))
                .collect(),
            groups: level(Scope::Group),
            site: level(Scope::Site),
            problems: Some(problems),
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
    use std::collections::BTreeMap;

    use super::{
        Aggregate, Baseline, FindingKind, TargetResult, aggregates, check_budgets,
        check_regressions, format_score, format_value,
    };
    use crate::audit::config::{AuditConfig, FormFactor, Regression, Scope};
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
            ..TargetResult::default()
        }
    }

    #[test]
    fn budgets_flag_scores_metrics_and_resources() {
        let config: AuditConfig = toml::from_str(
            "[web.budgets]\nperformance = 0.9\nlcp = 2500\ncls = 0.1\ninp = 200\n[web.budgets.resources]\nscript = { size = \"10 KB\", count = 3 }\n",
        )
        .unwrap();
        let found = check_budgets(
            result(0.85, 3000.0, 20_000.0).subject(),
            &config.web.budgets,
        );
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
                result(0.95, 1000.0, 100.0).subject(),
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
        let found = check_regressions(worse.subject(), &before, &Regression::default());
        let keys: Vec<&str> = found.iter().map(|f| f.key.as_str()).collect();
        assert_eq!(
            keys,
            vec!["performance", "lcp", "script.size"],
            "{found:#?}"
        );
        let noise = result(0.93, 2100.0, 10_500.0);
        assert!(
            check_regressions(noise.subject(), &before, &Regression::default()).is_empty(),
            "noise"
        );
    }

    #[test]
    fn a_score_between_two_points_is_not_rounded_onto_its_budget() {
        for (score, shown) in [
            (0.955, "95.5"),
            (0.57, "57"),
            (1.0, "100"),
            (0.0, "0"),
            (0.29, "29"),
        ] {
            assert_eq!(format_score(score), shown);
        }
        let median = result(0.955, 1000.0, 1.0).median;
        assert_eq!(format_value(&median, "performance"), "95.5");
        assert_eq!(format_value(&median, "lcp"), "1000 ms");
        assert_eq!(format_value(&median, "tbt"), "no value");
    }

    #[test]
    fn baseline_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested/baseline.json");
        assert!(Baseline::load(&path).unwrap().is_none(), "missing");
        let baseline = Baseline::new(&[result(0.9, 1.0, 1.0)], &[], BTreeMap::new());
        baseline.save(&path).unwrap();
        let loaded = Baseline::load(&path).unwrap().unwrap();
        assert_eq!(loaded, baseline, "same");
        assert!(loaded.entries.contains_key("/ [mobile]"), "key");
    }

    #[test]
    fn groups_globs_and_the_site_have_their_own_medians() {
        let page = |target: &str, group: &str, score: f64| TargetResult {
            target: target.to_owned(),
            path: target.to_owned(),
            group: group.to_owned(),
            ..result(score, 1000.0, 1.0)
        };
        let results = [
            page("/", "/", 0.5),
            page("/blog/a", "/blog/*", 0.7),
            page("/blog/b", "/blog/*", 0.9),
            page("/docs/x", "/docs/x", 1.0),
        ];
        let web = |text: &str| toml::from_str::<AuditConfig>(text).unwrap().web;
        let config = web("[web.group-budgets.\"/{docs,blog}/**\"]\nperformance = 0.95\n");
        let budgets = &config.group_budgets;
        let levels = aggregates(&results, &config).unwrap();
        let shown: Vec<(Scope, &str, usize, f64)> = levels
            .iter()
            .map(|level: &Aggregate| {
                (
                    level.scope,
                    level.target.as_str(),
                    level.pages,
                    level.median.scores["performance"],
                )
            })
            .collect();
        assert_eq!(
            shown,
            [
                (Scope::Group, "/blog/*", 2, 0.8),
                (Scope::Group, "/{docs,blog}/**", 3, 0.9),
                (Scope::Site, "all pages", 4, 0.8),
            ]
        );
        let found = check_budgets(levels[1].subject(), &budgets["/{docs,blog}/**"]);
        assert_eq!(found[0].scope, Scope::Group);
        let baseline = Baseline::new(&results, &levels, BTreeMap::new());
        assert!(baseline.before(Scope::Group, "/blog/* [mobile]").is_some());
        assert!(baseline.before(Scope::Site, "all pages [mobile]").is_some());
        assert!(baseline.before(Scope::Page, "/blog/* [mobile]").is_none());
        let alone = &results[..1];
        assert_eq!(aggregates(alone, &web("")).unwrap(), [], "same as the page");
        let config = web(
            "[web.group-budgets.\"/\"]\nperformance = 0.9\n[web.site-budgets]\nperformance = 0.9\n",
        );
        let scopes = |config: &crate::audit::config::WebConfig| -> Vec<Scope> {
            let levels = aggregates(alone, config).unwrap();
            levels.iter().map(|level| level.scope).collect()
        };
        assert_eq!(scopes(&config), [Scope::Group, Scope::Site], "budgets");
        let config = web("[web.regression]\nlevels = [\"site\"]\n");
        assert_eq!(scopes(&config), [Scope::Site], "no page level");
    }
}
