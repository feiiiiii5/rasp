use std::collections::{BTreeMap, BTreeSet};
use std::io::Write as _;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::SystemTime;

use anyhow::{Result, bail};

use super::budget::{Finding, MeasuredAgain, TargetResult};
use super::config::FormFactor;
use super::discover::Folder;
use super::judge::Limits;
use super::lighthouse::{self, Measurement, Options, Refused, Run};
use super::live::Headers;
use super::pages::PathGlobs;
use super::problem::Audits;
use super::store::{Record, Store, changed_since, file_print};
use super::summary::Failure;
use super::worker::Worker;

const ALWAYS_READ: [&str; 2] = ["/robots.txt", "/favicon.ico"];

#[derive(Debug, Clone)]
pub(crate) struct Job {
    pub(crate) target: String,
    pub(crate) name: Option<String>,
    pub(crate) group: String,
    pub(crate) path: String,
    pub(crate) url: String,
    pub(crate) address: String,
    pub(crate) form_factor: FormFactor,
    pub(crate) folder: Option<Folder>,
    pub(crate) limits: Limits,
}

impl Job {
    fn key(&self, store: &Store) -> String {
        store.key(&self.address, self.form_factor.name())
    }

    fn label(&self) -> String {
        super::budget::result_key(&self.target, self.form_factor)
    }
}

#[derive(Debug)]
pub(crate) struct Settings<'a> {
    pub(crate) lighthouse: Options<'a>,
    pub(crate) runs: usize,
    pub(crate) workers: usize,
    pub(crate) store: &'a Store,
    pub(crate) fresh: bool,
    pub(crate) allow_redirects: &'a PathGlobs,
}

#[derive(Debug, Default)]
pub(crate) struct Outcome {
    pub(crate) results: Vec<TargetResult>,
    pub(crate) failed: Vec<Failure>,
    pub(crate) audits: Audits,
    pub(crate) reused: usize,
    pub(crate) resumed: usize,
}

const CHANGED: &str = "its files changed while it was measured";

enum Done {
    Measured {
        record: Box<Record>,
        retried: Vec<String>,
        resumed: bool,
    },
    Reused(Box<Record>),
    Failed(String),
}

pub(crate) fn progress(text: &str) {
    let mut err = std::io::stderr().lock();
    drop(writeln!(err, "{}", super::report::inert(text)));
}

fn performance(measurement: &Measurement) -> f64 {
    measurement
        .scores
        .get("performance")
        .copied()
        .unwrap_or(0.0)
}

fn measure(
    job: &Job,
    settings: &Settings<'_>,
    worker: &mut Option<Worker>,
) -> Result<(Record, Vec<String>)> {
    let started = SystemTime::now();
    let own = |folder| {
        let url = url::Url::parse(&job.url).ok()?;
        file_print(folder, url.path())
    };
    let own_before = job.folder.as_ref().and_then(own);
    let mut runs: Vec<Run> = Vec::new();
    let mut retried = Vec::new();
    while runs.len() < settings.runs {
        match lighthouse::run_once(worker, &settings.lighthouse, &job.url, job.form_factor) {
            Ok(run) => runs.push(run),
            Err(error)
                if retried.is_empty()
                    && error.downcast_ref::<Refused>().is_none()
                    && error.downcast_ref::<std::io::Error>().is_none() =>
            {
                retried.push(format!("{error:#}"));
            }
            Err(error) => return Err(error),
        }
    }
    let mut warnings: Vec<String> = Vec::new();
    let mut requested: BTreeSet<String> = BTreeSet::new();
    let mut served: BTreeSet<String> = BTreeSet::new();
    let mut elsewhere: BTreeSet<String> = BTreeSet::new();
    let moved = runs.iter().find_map(|run| run.moved.clone());
    for run in &mut runs {
        add_new(&mut warnings, std::mem::take(&mut run.warnings));
        requested.append(&mut run.requested);
        served.append(&mut run.served);
        elsewhere.append(&mut run.elsewhere);
    }
    let samples: Vec<Measurement> = runs.iter().map(|run| run.measurement.clone()).collect();
    let median = lighthouse::median(&samples);
    let middle = performance(&median);
    let typical = runs
        .into_iter()
        .min_by(|a, b| {
            let distance = |run: &Run| (performance(&run.measurement) - middle).abs();
            distance(a).total_cmp(&distance(b))
        })
        .unwrap_or_default();
    if job.folder.is_none() {
        elsewhere.clear();
    }
    let elsewhere: Option<BTreeMap<String, String>> = elsewhere
        .into_iter()
        .map(|url| settings.store.print_of(&url).map(|print| (url, print)))
        .collect();
    let mut touched = job.folder.as_ref().and_then(own) != own_before;
    let files = job.folder.as_ref().map(|folder| {
        requested.extend(ALWAYS_READ.map(|path| format!("{}{path}", folder.mount)));
        requested.extend(url::Url::parse(&job.url).map(|url| url.path().to_owned()));
        touched |= requested
            .iter()
            .any(|address| changed_since(folder, address, started))
            || served.iter().any(|address| folder.file(address).is_none());
        requested
            .iter()
            .map(|address| (address.clone(), file_print(folder, address)))
            .collect()
    });
    let record = Record {
        saved: 0,
        touched,
        files,
        elsewhere,
        audits: typical.audits,
        result: TargetResult {
            target: job.target.clone(),
            form_factor: job.form_factor,
            runs: samples.len(),
            median,
            moved,
            warnings,
            problems: typical.problems,
            ..TargetResult::default()
        },
        samples,
    };
    Ok((record, retried))
}

fn add_new(known: &mut Vec<String>, more: impl IntoIterator<Item = String>) {
    for text in more {
        if !known.contains(&text) {
            known.push(text);
        }
    }
}

fn combined(first: Record, second: Record, because: Vec<String>) -> Record {
    let mut samples = first.samples;
    samples.extend(second.samples);
    let all = lighthouse::median(&samples);
    let mut median = first.result.median.clone();
    median.metrics = all.metrics;
    median.scores.extend(
        all.scores
            .into_iter()
            .filter(|(key, _)| key == "performance"),
    );
    let (mut one, two) = (first.result, second.result);
    let measured_again = MeasuredAgain {
        because,
        measurements: [one.median.clone(), two.median.clone()],
    };
    add_new(&mut one.warnings, two.warnings);
    Record {
        saved: 0,
        touched: false,
        files: first
            .files
            .zip(second.files)
            .map(|(a, b)| a.into_iter().chain(b).collect()),
        elsewhere: first
            .elsewhere
            .zip(second.elsewhere)
            .map(|(a, b)| a.into_iter().chain(b).collect()),
        audits: first.audits,
        result: TargetResult {
            runs: samples.len(),
            median,
            moved: one.moved.or(two.moved),
            measured_again: Some(measured_again),
            ..one
        },
        samples,
    }
}

fn moved_away(job: &Job, settings: &Settings<'_>, result: &TargetResult) -> Option<String> {
    let to = result.moved.as_deref()?;
    scored_another_page(&job.path, &job.url, to, settings.allow_redirects)
}

fn unsure(job: &Job, settings: &Settings<'_>, result: &TargetResult) -> Vec<Finding> {
    if result.measured_again.is_some() || moved_away(job, settings, result).is_some() {
        return Vec::new();
    }
    job.limits.timing_failures(result)
}

fn changed_after(job: &Job, record: &Record) -> bool {
    job.folder.as_ref().is_some_and(|folder| {
        record
            .files
            .iter()
            .flatten()
            .any(|(file, print)| file_print(folder, file) != *print)
    })
}

fn cannot_confirm(
    job: &Job,
    settings: &Settings<'_>,
    because: &[String],
    first: &TargetResult,
    second: &TargetResult,
) -> Option<String> {
    let has = |result: &TargetResult, key: &String| {
        result.median.scores.contains_key(key) || result.median.metrics.contains_key(key)
    };
    moved_away(job, settings, second).or_else(|| {
        let key = because
            .iter()
            .find(|key| has(first, key) && !has(second, key))?;
        Some(format!(
            "Lighthouse reported no {}",
            super::budget::metric_label(key)
        ))
    })
}

fn measure_again(
    job: &Job,
    settings: &Settings<'_>,
    worker: &mut Option<Worker>,
    first: &Record,
    because: Vec<String>,
) -> Result<(Record, Vec<String>)> {
    if first.touched {
        bail!(CHANGED);
    }
    let (second, retried) = measure(job, settings, worker)?;
    if second.touched || changed_after(job, first) {
        bail!(CHANGED);
    }
    if let Some(reason) = cannot_confirm(job, settings, &because, &first.result, &second.result) {
        bail!(reason);
    }
    Ok((combined(first.clone(), second, because), retried))
}

fn save(job: &Job, store: Option<&Store>, record: &Record) {
    let Some(store) = store else {
        return;
    };
    if record.touched || record.elsewhere.is_none() {
        return store.forget(&job.key(store));
    }
    if let Err(error) = store.save(&job.key(store), record.clone()) {
        progress(&format!(
            "rasp audit: cannot keep the result of {}: {error:#}",
            job.target
        ));
    }
}

fn perform(job: &Job, settings: &Settings<'_>, worker: &mut Option<Worker>) -> Result<Done> {
    let store =
        (job.folder.is_some() || settings.lighthouse.headers.is_empty()).then_some(settings.store);
    let saved = store
        .filter(|_| !settings.fresh)
        .and_then(|store| store.load(&job.key(store), job.folder.as_ref()));
    let reused = saved.is_some();
    let (first, mut retried) = match saved {
        Some(record) => (record, Vec::new()),
        None => match measure(job, settings, worker) {
            Ok((record, retried)) => {
                save(job, store, &record);
                (record, retried)
            }
            Err(error) if error.downcast_ref::<std::io::Error>().is_some() => return Err(error),
            Err(error) => return Ok(Done::Failed(format!("{error:#}"))),
        },
    };
    let done = |record: Record, retried: Vec<String>| {
        let record = Box::new(record.without_files());
        if reused {
            Done::Reused(record)
        } else {
            Done::Measured {
                record,
                retried,
                resumed: false,
            }
        }
    };
    let failures = unsure(job, settings, &first.result);
    if failures.is_empty() {
        return Ok(done(first, retried));
    }
    let say = |line: &str| progress(&settings.lighthouse.headers.redact(line));
    let last = if reused { "saved" } else { "first" };
    let messages: Vec<&str> = failures.iter().map(|f| f.message.as_str()).collect();
    say(&format!(
        "rasp audit: {} is measured again, because its {last} result failed: {}",
        job.label(),
        messages.join("; ")
    ));
    let mut because = Vec::new();
    add_new(
        &mut because,
        failures.into_iter().map(|failure| failure.key),
    );
    match measure_again(job, settings, worker, &first, because) {
        Ok((record, more)) => {
            retried.extend(more);
            save(job, store, &record);
            Ok(Done::Measured {
                resumed: reused && job.folder.is_none(),
                record: Box::new(record.without_files()),
                retried,
            })
        }
        Err(error) => {
            say(&format!(
                "rasp audit: {} could not be measured again, so its {last} result counts: {}",
                job.label(),
                in_short(&format!("{error:#}"))
            ));
            Ok(done(first, retried))
        }
    }
}

fn scores(result: &TargetResult) -> String {
    super::config::CATEGORIES
        .iter()
        .filter_map(|category| {
            let score = super::budget::format_score(result.score(category)?);
            Some(format!("{} {score}", super::budget::metric_label(category)))
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn in_short(text: &str) -> String {
    let mut lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
    let first = lines.next().unwrap_or(text);
    lines
        .next()
        .filter(|_| first.ends_with(':'))
        .map_or_else(|| first.to_owned(), |reason| format!("{first} {reason}"))
}

fn tell(job: &Job, done: &Done, finished: usize, total: usize, headers: &Headers) {
    let progress = |line: &str| progress(&headers.redact(line));
    let page = job.label();
    let head = format!("rasp audit: {finished}/{total} {page}");
    match done {
        Done::Measured {
            record, retried, ..
        } => {
            for reason in retried {
                progress(&format!(
                    "rasp audit: {page} needed a second try: {}",
                    in_short(reason)
                ));
            }
            progress(&format!("{head} {}", scores(&record.result)));
        }
        Done::Reused(record) => {
            progress(&format!("{head} {} (unchanged)", scores(&record.result)));
        }
        Done::Failed(reason) => progress(&format!("{head} failed: {}", in_short(reason))),
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn failure(job: &Job, message: String) -> Failure {
    Failure {
        target: job.target.clone(),
        url: job.url.clone(),
        form_factor: Some(job.form_factor),
        message,
    }
}

pub(crate) fn scored_another_page(
    path: &str,
    url: &str,
    to: &str,
    allowed: &PathGlobs,
) -> Option<String> {
    if allowed.matches(path) {
        return None;
    }
    if to.starts_with("chrome-error:") {
        return Some("it leaves for an address that Chrome could not open".to_owned());
    }
    let to = url::Url::parse(url)
        .ok()
        .map(|url| super::live::origin(&url))
        .and_then(|origin| to.strip_prefix(&origin))
        .filter(|path| path.starts_with('/'))
        .unwrap_or(to);
    Some(format!(
        "it ends on {to}, so the result would be that of another page; audit that one, exclude this one, or list it in allow-redirects under [audit.web]"
    ))
}

pub(crate) fn run(jobs: &[Job], settings: &Settings<'_>) -> Result<Outcome> {
    let next = AtomicUsize::new(0);
    let stop = AtomicBool::new(false);
    let finished = Mutex::new(Vec::with_capacity(jobs.len()));
    let broken = Mutex::new(None);
    std::thread::scope(|scope| {
        for _ in 0..settings.workers.clamp(1, jobs.len().max(1)) {
            drop(scope.spawn(|| {
                let mut worker = None;
                while !stop.load(Ordering::Relaxed) {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    let Some(job) = jobs.get(index) else {
                        break;
                    };
                    match perform(job, settings, &mut worker) {
                        Ok(done) => {
                            let mut finished = lock(&finished);
                            tell(
                                job,
                                &done,
                                finished.len() + 1,
                                jobs.len(),
                                settings.lighthouse.headers,
                            );
                            finished.push((index, done));
                        }
                        Err(error) => {
                            stop.store(true, Ordering::Relaxed);
                            _ = lock(&broken).get_or_insert(error);
                        }
                    }
                }
            }));
        }
    });
    if let Some(error) = broken.into_inner().unwrap_or_else(PoisonError::into_inner) {
        return Err(error);
    }
    let mut finished = finished
        .into_inner()
        .unwrap_or_else(PoisonError::into_inner);
    finished.sort_by_key(|(index, _)| *index);
    let mut outcome = Outcome::default();
    for (index, done) in finished {
        let Some(job) = jobs.get(index) else {
            continue;
        };
        let record = match done {
            Done::Measured {
                record, resumed, ..
            } => {
                outcome.resumed += usize::from(resumed);
                record
            }
            Done::Reused(record) => {
                if job.folder.is_some() {
                    outcome.reused += 1;
                } else {
                    outcome.resumed += 1;
                }
                record
            }
            Done::Failed(message) => {
                outcome.failed.push(failure(job, message));
                continue;
            }
        };
        let Record { result, audits, .. } = *record;
        if let Some(message) = moved_away(job, settings, &result) {
            outcome.failed.push(failure(job, message));
            continue;
        }
        outcome.audits.extend(audits);
        outcome.results.push(TargetResult {
            target: job.target.clone(),
            name: job.name.clone(),
            path: job.path.clone(),
            group: job.group.clone(),
            url: job.url.clone(),
            ..result
        });
    }
    jobs.iter()
        .filter(|job| job.folder.is_none())
        .for_each(|job| settings.store.forget(&job.key(settings.store)));
    settings.store.tidy();
    Ok(outcome)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::path::{Path, PathBuf};
    use std::time::Duration;

    use super::{Done, Job, Options, PathGlobs, Settings, combined, perform, unsure};
    use crate::audit::budget::{MeasuredAgain, TargetResult};
    use crate::audit::config::{Budgets, FormFactor, Regression};
    use crate::audit::discover::Folder;
    use crate::audit::judge::Limits;
    use crate::audit::lighthouse::{Measurement, Resource, median};
    use crate::audit::live::Headers;
    use crate::audit::problem::Problem;
    use crate::audit::runtime::{Engine, Runtime};
    use crate::audit::store::{Record, Store, file_print};

    fn scored(performance: f64) -> Measurement {
        Measurement {
            scores: [("performance".to_owned(), performance)].into(),
            ..Measurement::default()
        }
    }

    fn strict() -> Limits {
        Limits {
            budgets: Budgets {
                performance: Some(0.95),
                ..Budgets::default()
            },
            ..Limits::default()
        }
    }

    fn job(root: &Path, limits: Limits) -> Job {
        Job {
            target: "/".to_owned(),
            name: None,
            group: String::new(),
            path: "/".to_owned(),
            url: "http://127.0.0.1:1/".to_owned(),
            address: root.display().to_string(),
            form_factor: FormFactor::Mobile,
            folder: Some(Folder {
                dir: root.to_path_buf(),
                mount: String::new(),
            }),
            limits,
        }
    }

    fn with_settings<T>(root: &Path, act: impl FnOnce(&Settings<'_>, &Store) -> T) -> T {
        let runtime = Runtime {
            chrome: root.join("no-chrome"),
            chrome_label: "Chrome".to_owned(),
            engine: Engine::Program(root.join("no-lighthouse")),
            lighthouse_label: "Lighthouse 1".to_owned(),
        };
        let store = Store::open(root, &runtime, 1);
        let settings = Settings {
            lighthouse: Options {
                runtime: &runtime,
                headers: &Headers::default(),
                timeout: Duration::from_secs(5),
            },
            runs: 1,
            workers: 1,
            store: &store,
            fresh: false,
            allow_redirects: &PathGlobs::default(),
        };
        act(&settings, &store)
    }

    fn again(median: Measurement, limits: Limits) -> Vec<String> {
        let result = TargetResult {
            median,
            ..TargetResult::default()
        };
        again_for(&result, limits)
    }

    fn again_for(result: &TargetResult, limits: Limits) -> Vec<String> {
        with_settings(Path::new("/nowhere"), |settings, _| {
            unsure(&job(Path::new("/nowhere"), limits), settings, result)
                .into_iter()
                .map(|finding| finding.key)
                .collect()
        })
    }

    #[test]
    fn a_result_is_measured_again_only_when_it_fails() {
        let limits = || {
            let mut limits = strict();
            limits.budgets.inp = Some(200.0);
            limits
        };
        assert_eq!(again(scored(0.94), limits()), ["performance"], "below");
        assert!(again(scored(0.95), limits()).is_empty(), "INP has no value");
        assert!(again(scored(1.0), limits()).is_empty(), "above");
        assert!(again(scored(0.1), Limits::default()).is_empty(), "no limit");
        assert_eq!(again(Measurement::default(), limits()), ["performance"]);
    }

    #[test]
    fn only_values_that_depend_on_timing_are_measured_again() {
        let budgets: Budgets = toml::from_str(
            "performance = 1\naccessibility = 1\nbest-practices = 1\nseo = 1\nlcp = 1\ncls = 1\ntbt = 1\nfcp = 1\nsi = 1\nresources = { script = { size = 1, count = 1 } }\n",
        )
        .unwrap();
        let of = |keys: &[&str], value: f64| -> BTreeMap<String, f64> {
            keys.iter().map(|key| ((*key).to_owned(), value)).collect()
        };
        let measured = Measurement {
            scores: of(
                &["performance", "accessibility", "best-practices", "seo"],
                0.5,
            ),
            metrics: of(&["lcp", "cls", "tbt", "fcp", "si"], 2.0),
            resources: [(
                "script".to_owned(),
                Resource {
                    size: 2.0,
                    count: 2.0,
                },
            )]
            .into(),
        };
        let limits = Limits {
            budgets,
            ..Limits::default()
        };
        let result = TargetResult {
            median: measured.clone(),
            ..TargetResult::default()
        };
        assert_eq!(limits.findings(&result).len(), 11);
        let mut keys = again(measured, limits);
        keys.sort_unstable();
        assert_eq!(keys, ["cls", "fcp", "lcp", "performance", "si", "tbt"]);
    }

    #[test]
    fn a_budget_of_the_other_form_factor_does_not_count() {
        let own = || Some(Box::new(strict().budgets));
        let desktop = Limits {
            budgets: Budgets {
                desktop: own(),
                ..Budgets::default()
            },
            ..Limits::default()
        };
        assert!(again(scored(0.9), desktop).is_empty(), "a mobile result");
        let mobile = Limits {
            budgets: Budgets {
                mobile: own(),
                ..Budgets::default()
            },
            ..Limits::default()
        };
        assert_eq!(again(scored(0.9), mobile), ["performance"]);
    }

    #[test]
    fn a_result_that_regressed_is_measured_again() {
        let limits = || Limits {
            before: Some(scored(1.0)),
            regression: Regression::default(),
            ..Limits::default()
        };
        assert_eq!(again(scored(0.94), limits()), ["performance"], "6 points");
        assert!(again(scored(0.95), limits()).is_empty(), "5 are allowed");
    }

    #[test]
    fn a_result_of_two_measurements_or_of_another_page_is_final() {
        let failed = TargetResult {
            median: scored(0.5),
            ..TargetResult::default()
        };
        assert_eq!(again_for(&failed, strict()), ["performance"]);
        let twice = TargetResult {
            measured_again: Some(MeasuredAgain::default()),
            ..failed.clone()
        };
        assert!(again_for(&twice, strict()).is_empty(), "twice");
        let moved = TargetResult {
            moved: Some("http://127.0.0.1:1/login/".to_owned()),
            ..failed
        };
        assert!(again_for(&moved, strict()).is_empty(), "moved");
    }

    fn record(scores: &[f64], files: &[(&str, &str)]) -> Record {
        let samples: Vec<Measurement> = scores.iter().copied().map(scored).collect();
        Record {
            files: Some(
                files
                    .iter()
                    .map(|(path, print)| ((*path).to_owned(), Some((*print).to_owned())))
                    .collect(),
            ),
            result: TargetResult {
                runs: samples.len(),
                median: median(&samples),
                problems: vec![Problem {
                    audit: format!("{scores:?}"),
                    ..Problem::default()
                }],
                warnings: vec!["same".to_owned(), format!("{scores:?}")],
                ..TargetResult::default()
            },
            samples,
            elsewhere: Some(BTreeMap::new()),
            ..Record::default()
        }
    }

    #[test]
    fn two_measurements_count_as_one_with_all_runs() {
        let page = [("/", "one")];
        let first = record(&[0.5, 0.6, 0.9], &page);
        let second = record(&[0.7, 0.8, 1.0], &[("/", "one"), ("/late.js", "two")]);
        let both = combined(first, second, vec!["performance".to_owned()]);
        assert_eq!(both.result.median, scored(0.75), "not 0.7 of the medians");
        assert_eq!(both.result.runs, 6);
        assert_eq!(both.samples.len(), 6);
        let kept = both.result.measured_again.unwrap();
        assert_eq!(kept.measurements, [scored(0.6), scored(0.8)]);
        assert_eq!(both.files.unwrap().len(), 2, "every file either one loaded");
        assert_eq!(
            both.result.problems[0].audit, "[0.5, 0.6, 0.9]",
            "of the first"
        );
        assert_eq!(
            both.result.warnings,
            ["same", "[0.5, 0.6, 0.9]", "[0.7, 0.8, 1.0]"]
        );
    }

    #[test]
    fn two_measurements_are_kept_only_when_every_file_is_known() {
        let kept = |change: fn(&mut Record), second: bool| {
            let mut pair = [record(&[0.5], &[]), record(&[1.0], &[])];
            change(&mut pair[usize::from(second)]);
            let [first, second] = pair;
            combined(first, second, Vec::new()).elsewhere.is_some()
        };
        for second in [false, true] {
            assert!(kept(|_| {}, second));
            assert!(!kept(|record| record.elsewhere = None, second));
        }
    }

    #[test]
    fn only_values_that_depend_on_timing_come_from_both_measurements() {
        let [first, second] = [(0.9, 20.0), (1.0, 2.0)].map(|(score, size)| {
            let measured = Measurement {
                scores: ["performance", "seo"]
                    .map(|key| (key.to_owned(), score))
                    .into(),
                metrics: [("lcp".to_owned(), size)].into(),
                resources: [("image".to_owned(), Resource { size, count: size })].into(),
            };
            let mut record = record(&[score], &[]);
            record.samples = vec![measured.clone()];
            record.result.median = measured;
            record
        });
        let before = first.result.median.clone();
        let median = combined(first, second, Vec::new()).result.median;
        assert_eq!(median.scores["performance"], 0.95);
        assert_eq!(median.metrics["lcp"], 11.0);
        assert_eq!(median.scores["seo"], 0.9);
        assert_eq!(median.resources, before.resources);
    }

    #[test]
    fn a_value_that_only_one_measurement_has_still_counts() {
        let slow = Measurement {
            metrics: [("lcp".to_owned(), 9000.0)].into(),
            ..scored(0.5)
        };
        let mut first = record(&[0.5], &[]);
        first.samples = vec![slow.clone()];
        first.result.median = slow;
        let both = combined(first, record(&[0.5], &[]), vec!["lcp".to_owned()]);
        assert_eq!(both.result.median.metrics["lcp"], 9000.0);
    }

    #[test]
    fn a_saved_failure_stays_when_lighthouse_cannot_start() {
        let dir = tempfile::tempdir().unwrap();
        let root: PathBuf = dir.path().canonicalize().unwrap();
        std::fs::write(root.join("index.html"), "one").unwrap();
        let job = job(&root, strict());
        with_settings(&root, |settings, store| {
            assert!(perform(&job, settings, &mut None).is_err(), "nothing saved");
            let folder = job.folder.as_ref().unwrap();
            let saved = Record {
                files: Some([("/".to_owned(), file_print(folder, "/"))].into()),
                ..record(&[0.5], &[])
            };
            store.save(&job.key(store), saved).unwrap();
            let Ok(Done::Reused(kept)) = perform(&job, settings, &mut None) else {
                panic!("the saved failure is lost");
            };
            assert_eq!(kept.result.median, scored(0.5));
            assert_eq!(kept.result.measured_again, None, "still to be confirmed");
        });
    }
}
