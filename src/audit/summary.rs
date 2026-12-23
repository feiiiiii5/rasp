use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use super::budget::{Aggregate, Baseline, Finding, FindingKind, TargetResult};
use super::config::{CATEGORIES, FormFactor, METRICS};
use super::pages::{LeftOut, Shard};
use super::problem::{Audits, Place, Source};
use crate::diagnostic::{Diagnostic, Severity};

const MOST_CAUSES: usize = 50;
const MOST_EXAMPLES: usize = 20;
const NOTICEABLE: f64 = 0.01;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Failure {
    pub(crate) target: String,
    pub(crate) url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) form_factor: Option<FormFactor>,
    pub(crate) message: String,
}

impl Failure {
    pub(crate) fn page(&self) -> String {
        self.form_factor.map_or_else(
            || self.target.clone(),
            |form_factor| format!("{} [{}]", self.target, form_factor.name()),
        )
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Cause {
    #[serde(flatten)]
    pub(crate) place: Place,
    pub(crate) pages: usize,
    pub(crate) elements: usize,
    pub(crate) examples: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) source: Option<Source>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Shared {
    pub(crate) audit: String,
    pub(crate) title: String,
    pub(crate) fix: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) help: Option<String>,
    pub(crate) points: BTreeMap<String, f64>,
    pub(crate) results: usize,
    pub(crate) pages: Vec<String>,
    pub(crate) causes: Vec<Cause>,
    #[serde(default)]
    pub(crate) more_causes: usize,
}

impl Shared {
    pub(crate) fn weight(&self) -> f64 {
        #[expect(clippy::cast_precision_loss, reason = "page counts are small")]
        let results = self.results as f64;
        self.points.values().sum::<f64>() * results
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Change {
    pub(crate) target: String,
    pub(crate) form_factor: FormFactor,
    pub(crate) key: String,
    pub(crate) before: f64,
    pub(crate) now: f64,
}

impl Change {
    pub(crate) fn better(&self) -> bool {
        if CATEGORIES.contains(&self.key.as_str()) {
            self.now > self.before
        } else {
            self.now < self.before
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ProblemChange {
    pub(crate) audit: String,
    pub(crate) title: String,
    pub(crate) before: usize,
    pub(crate) now: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Changes {
    pub(crate) scores: Vec<Change>,
    pub(crate) problems: Vec<ProblemChange>,
    pub(crate) new_pages: Vec<String>,
}

impl Changes {
    pub(crate) const fn is_empty(&self) -> bool {
        self.scores.is_empty() && self.problems.is_empty() && self.new_pages.is_empty()
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct Report {
    pub(crate) passed: bool,
    pub(crate) lighthouse: Option<String>,
    pub(crate) chrome: Option<String>,
    pub(crate) runs: usize,
    #[serde(default)]
    pub(crate) sites: Vec<String>,
    #[serde(default)]
    pub(crate) sitemaps: Vec<String>,
    #[serde(default)]
    pub(crate) notes: Vec<String>,
    pub(crate) results: Vec<TargetResult>,
    #[serde(default)]
    pub(crate) reused: usize,
    #[serde(default)]
    pub(crate) static_pages: usize,
    #[serde(default)]
    pub(crate) failed: Vec<Failure>,
    #[serde(default)]
    pub(crate) left_out: Vec<LeftOut>,
    #[serde(default)]
    pub(crate) medians: Vec<Aggregate>,
    #[serde(default)]
    pub(crate) problems: Vec<Shared>,
    pub(crate) findings: Vec<Finding>,
    #[serde(rename = "static")]
    pub(crate) static_findings: Vec<Diagnostic>,
    pub(crate) baseline: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) changes: Option<Changes>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) shard: Option<Shard>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) plan: Option<String>,
}

impl Report {
    pub(crate) fn redact(&mut self, hide: &dyn Fn(&str) -> String) {
        let hide = |text: &mut String| *text = hide(text);
        self.sites.iter_mut().for_each(hide);
        self.sitemaps.iter_mut().for_each(hide);
        self.notes.iter_mut().for_each(hide);
        for result in &mut self.results {
            hide(&mut result.target);
            hide(&mut result.path);
            hide(&mut result.group);
            hide(&mut result.url);
            result.name.iter_mut().for_each(hide);
            result.warnings.iter_mut().for_each(hide);
        }
        for failure in &mut self.failed {
            hide(&mut failure.target);
            hide(&mut failure.url);
            hide(&mut failure.message);
        }
        for left in &mut self.left_out {
            hide(&mut left.page);
            hide(&mut left.group);
        }
        for shared in &mut self.problems {
            shared.pages.iter_mut().for_each(hide);
        }
        for finding in &mut self.findings {
            hide(&mut finding.target);
            hide(&mut finding.message);
        }
        for diagnostic in &mut self.static_findings {
            hide(&mut diagnostic.path);
            hide(&mut diagnostic.message);
        }
    }

    pub(crate) fn static_errors(&self) -> usize {
        self.static_findings
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .count()
    }

    pub(crate) fn failures(&self) -> usize {
        self.findings.iter().filter(|f| f.fails()).count()
    }

    pub(crate) fn pages(&self) -> usize {
        let pages: BTreeSet<&str> = self
            .results
            .iter()
            .map(|result| result.target.as_str())
            .chain(self.failed.iter().map(|failure| failure.target.as_str()))
            .collect();
        pages.len()
    }

    pub(crate) fn finish(&mut self) {
        self.results.sort_by(|a, b| {
            let ((low_a, sum_a), (low_b, sum_b)) = (a.badness(), b.badness());
            low_a.total_cmp(&low_b).then(sum_a.total_cmp(&sum_b))
        });
        for result in &mut self.results {
            for problem in &mut result.problems {
                problem.places.clear();
            }
        }
        let measured: BTreeSet<String> = self
            .failed
            .iter()
            .filter(|failure| failure.form_factor.is_some())
            .map(|failure| failure.target.clone())
            .collect();
        self.failed
            .retain(|failure| failure.form_factor.is_some() || !measured.contains(&failure.target));
        self.passed = self.failures() == 0 && self.failed.is_empty() && self.static_errors() == 0;
    }

    pub(crate) fn problem_counts(&self) -> BTreeMap<String, usize> {
        self.problems
            .iter()
            .map(|problem| (problem.audit.clone(), problem.pages.len()))
            .collect()
    }
}

struct Gathered<'a> {
    place: &'a Place,
    pages: BTreeSet<&'a str>,
    elements: usize,
}

fn causes(affected: &[(&TargetResult, &[Place])]) -> (Vec<Cause>, usize) {
    let mut gathered: BTreeMap<String, Gathered<'_>> = BTreeMap::new();
    for (result, places) in affected {
        let mut here: BTreeMap<String, usize> = BTreeMap::new();
        for place in *places {
            let signature = place.signature();
            let entry = gathered
                .entry(signature.clone())
                .or_insert_with(|| Gathered {
                    place,
                    pages: BTreeSet::new(),
                    elements: 0,
                });
            _ = entry.pages.insert(result.target.as_str());
            *here.entry(signature).or_default() += 1;
        }
        for (signature, count) in here {
            if let Some(entry) = gathered.get_mut(&signature) {
                entry.elements = entry.elements.max(count);
            }
        }
    }
    let mut all: Vec<Cause> = gathered
        .into_values()
        .map(|found| Cause {
            place: found.place.clone(),
            pages: found.pages.len(),
            elements: found.elements,
            examples: found
                .pages
                .iter()
                .take(MOST_EXAMPLES)
                .map(|page| (*page).to_owned())
                .collect(),
            source: None,
        })
        .collect();
    let more = trim(&mut all);
    (all, more)
}

fn trim(causes: &mut Vec<Cause>) -> usize {
    causes.sort_by(|a, b| {
        b.pages
            .cmp(&a.pages)
            .then_with(|| b.elements.cmp(&a.elements))
    });
    let more = causes.len().saturating_sub(MOST_CAUSES);
    causes.truncate(MOST_CAUSES);
    more
}

pub(crate) fn shared(results: &[TargetResult], audits: &Audits) -> Vec<Shared> {
    type Affected<'a> = Vec<(&'a TargetResult, &'a [Place])>;
    let mut by_audit: BTreeMap<&str, (BTreeMap<String, f64>, Affected<'_>)> = BTreeMap::new();
    for result in results {
        for problem in &result.problems {
            let (points, affected) = by_audit.entry(&problem.audit).or_default();
            for (category, lost) in &problem.points {
                *points.entry(category.clone()).or_default() += lost;
            }
            affected.push((result, &problem.places));
        }
    }
    let mut all: Vec<Shared> = by_audit
        .into_iter()
        .map(|(audit, (points, affected))| {
            #[expect(clippy::cast_precision_loss, reason = "page counts are small")]
            let results = affected.len() as f64;
            let about = audits.get(audit).cloned().unwrap_or_default();
            let pages: BTreeSet<&str> = affected.iter().map(|(r, _)| r.target.as_str()).collect();
            let (causes, more_causes) = causes(&affected);
            Shared {
                audit: audit.to_owned(),
                title: about.title,
                fix: about.fix,
                help: about.help,
                points: points
                    .into_iter()
                    .map(|(category, lost)| (category, lost / results))
                    .collect(),
                results: affected.len(),
                pages: pages.into_iter().map(str::to_owned).collect(),
                causes,
                more_causes,
            }
        })
        .collect();
    heaviest_first(&mut all);
    all
}

fn heaviest_first(problems: &mut [Shared]) {
    problems.sort_by(|a, b| b.weight().total_cmp(&a.weight()));
}

fn join_points(one: &Shared, other: &Shared) -> BTreeMap<String, f64> {
    #[expect(clippy::cast_precision_loss, reason = "page counts are small")]
    let (first, second) = (one.results as f64, other.results as f64);
    let mut points: BTreeMap<String, f64> = one
        .points
        .iter()
        .map(|(category, lost)| (category.clone(), lost * first / (first + second)))
        .collect();
    for (category, lost) in &other.points {
        *points.entry(category.clone()).or_default() += lost * second / (first + second);
    }
    points
}

pub(crate) fn join(lists: impl IntoIterator<Item = Vec<Shared>>) -> Vec<Shared> {
    let mut joined: BTreeMap<String, Shared> = BTreeMap::new();
    for problem in lists.into_iter().flatten() {
        let Some(known) = joined.get_mut(&problem.audit) else {
            drop(joined.insert(problem.audit.clone(), problem));
            continue;
        };
        known.points = join_points(known, &problem);
        known.results += problem.results;
        known.pages.extend(problem.pages);
        known.more_causes += problem.more_causes;
        for cause in problem.causes {
            let signature = cause.place.signature();
            let same = known
                .causes
                .iter_mut()
                .find(|other| other.place.signature() == signature);
            if let Some(same) = same {
                same.pages += cause.pages;
                same.elements = same.elements.max(cause.elements);
                same.examples.extend(cause.examples);
                same.examples.truncate(MOST_EXAMPLES);
                same.source = same.source.take().or(cause.source);
            } else {
                known.causes.push(cause);
            }
        }
    }
    let mut all: Vec<Shared> = joined.into_values().collect();
    for problem in &mut all {
        problem.pages.sort();
        problem.pages.dedup();
        problem.more_causes += trim(&mut problem.causes);
    }
    heaviest_first(&mut all);
    all
}

pub(crate) fn changes(report: &Report, baseline: &Baseline) -> Changes {
    let mut changes = Changes::default();
    let mut new_pages = BTreeSet::new();
    for result in &report.results {
        let Some(before) = baseline.entries.get(&result.key()) else {
            if new_pages.insert(result.target.as_str()) {
                changes.new_pages.push(result.target.clone());
            }
            continue;
        };
        for category in CATEGORIES {
            let pair = before
                .scores
                .get(category)
                .copied()
                .zip(result.score(category));
            if let Some((before, now)) = pair
                && (now - before).abs() + 1e-9 >= NOTICEABLE
            {
                changes.scores.push(Change {
                    target: result.target.clone(),
                    form_factor: result.form_factor,
                    key: category.to_owned(),
                    before,
                    now,
                });
            }
        }
    }
    changes
        .scores
        .sort_by(|a, b| (a.now - a.before).total_cmp(&(b.now - b.before)));
    let now: BTreeSet<String> = report.results.iter().map(TargetResult::key).collect();
    let whole = baseline.entries.keys().all(|key| now.contains(key));
    if let Some(before) = baseline.problems.as_ref().filter(|_| whole) {
        let counts = report.problem_counts();
        let names: BTreeSet<&String> = before.keys().chain(counts.keys()).collect();
        for audit in names {
            let (was, is) = (
                before.get(audit).copied().unwrap_or(0),
                counts.get(audit).copied().unwrap_or(0),
            );
            if was != is {
                let title = report
                    .problems
                    .iter()
                    .find(|problem| problem.audit == *audit)
                    .map_or_else(|| audit.clone(), |problem| problem.title.clone());
                changes.problems.push(ProblemChange {
                    audit: audit.clone(),
                    title,
                    before: was,
                    now: is,
                });
            }
        }
    }
    changes
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Alike<'a> {
    pub(crate) worst: &'a Finding,
    pub(crate) others: Vec<&'a str>,
}

pub(crate) fn alike(findings: &[Finding]) -> Vec<Alike<'_>> {
    type Key<'a> = (FindingKind, super::config::Scope, &'a str, FormFactor);
    let mut order: Vec<Key<'_>> = Vec::new();
    let mut together: Vec<Vec<&Finding>> = Vec::new();
    for finding in findings {
        let key = (
            finding.kind,
            finding.scope,
            finding.key.as_str(),
            finding.form_factor,
        );
        let index = order.iter().position(|known| *known == key);
        if let Some(group) = index.and_then(|index| together.get_mut(index)) {
            group.push(finding);
        } else {
            order.push(key);
            together.push(vec![finding]);
        }
    }
    let badness = |finding: &Finding| {
        let gap = finding.actual.map_or(0.0, |actual| actual - finding.limit);
        let gap = if METRICS.contains(&finding.key.as_str()) || finding.key.contains('.') {
            gap
        } else {
            -gap
        };
        gap / finding.limit.abs().max(0.01)
    };
    together
        .into_iter()
        .filter_map(|mut group| {
            group.sort_by(|a, b| badness(b).total_cmp(&badness(a)));
            let (worst, others) = group.split_first()?;
            Some(Alike {
                worst,
                others: others.iter().map(|other| other.target.as_str()).collect(),
            })
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct AlikeStatic<'a> {
    pub(crate) first: &'a Diagnostic,
    pub(crate) others: Vec<&'a str>,
}

pub(crate) fn alike_static(findings: &[Diagnostic]) -> Vec<AlikeStatic<'_>> {
    let mut seen: BTreeMap<(&str, Severity, &str), usize> = BTreeMap::new();
    let mut all: Vec<AlikeStatic<'_>> = Vec::new();
    for finding in findings {
        let key = (
            finding.rule.as_str(),
            finding.severity,
            finding.message.as_str(),
        );
        let known = seen.get(&key).and_then(|index| all.get_mut(*index));
        if let Some(known) = known {
            if known.first.path != finding.path
                && known.others.last() != Some(&finding.path.as_str())
            {
                known.others.push(&finding.path);
            }
        } else {
            _ = seen.insert(key, all.len());
            all.push(AlikeStatic {
                first: finding,
                others: Vec::new(),
            });
        }
    }
    all.sort_by_key(|found| std::cmp::Reverse(found.first.severity));
    all
}
