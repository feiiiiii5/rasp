use std::collections::{BTreeMap, BTreeSet};
use std::io::Write as _;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::SystemTime;

use anyhow::Result;

use super::budget::TargetResult;
use super::config::FormFactor;
use super::discover::Folder;
use super::lighthouse::{self, Options, Refused, Run};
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
}

impl Job {
    fn key(&self, store: &Store) -> String {
        store.key(&self.address, self.form_factor.name())
    }
}

#[derive(Debug)]
pub(crate) struct Settings<'a> {
    pub(crate) lighthouse: Options<'a>,
    pub(crate) runs: usize,
    pub(crate) workers: usize,
    pub(crate) store: Option<&'a Store>,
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

enum Done {
    Measured(Box<Record>, Vec<String>),
    Reused(Box<Record>),
    Failed(String),
}

pub(crate) fn progress(text: &str) {
    let mut err = std::io::stderr().lock();
    drop(writeln!(err, "{}", super::report::inert(text)));
}

fn measure(
    job: &Job,
    settings: &Settings<'_>,
    worker: &mut Option<Worker>,
) -> Result<(Record, Vec<String>)> {
    let started = SystemTime::now();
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
    let mut elsewhere: BTreeSet<String> = BTreeSet::new();
    let moved = runs.iter().find_map(|run| run.moved.clone());
    for run in &mut runs {
        for warning in run.warnings.drain(..) {
            if !warnings.contains(&warning) {
                warnings.push(warning);
            }
        }
        requested.append(&mut run.requested);
        elsewhere.append(&mut run.elsewhere);
    }
    let measurements: Vec<_> = runs.iter().map(|run| run.measurement.clone()).collect();
    let median = lighthouse::median(&measurements);
    let performance =
        |scores: &BTreeMap<String, f64>| scores.get("performance").copied().unwrap_or(0.0);
    let middle = performance(&median.scores);
    let typical = runs
        .into_iter()
        .min_by(|a, b| {
            let distance = |run: &Run| (performance(&run.measurement.scores) - middle).abs();
            distance(a).total_cmp(&distance(b))
        })
        .unwrap_or_default();
    let prints: Option<BTreeMap<String, String>> =
        settings.store.filter(|_| job.folder.is_some()).map_or_else(
            || Some(BTreeMap::new()),
            |store| {
                elsewhere
                    .into_iter()
                    .map(|url| store.print_of(&url).map(|print| (url, print)))
                    .collect()
            },
        );
    let files = job.folder.as_ref().map(|folder| {
        requested.extend(ALWAYS_READ.map(|path| format!("{}{path}", folder.mount)));
        requested.extend(url::Url::parse(&job.url).map(|url| url.path().to_owned()));
        if prints.is_none()
            || requested
                .iter()
                .any(|address| changed_since(folder, address, started))
        {
            return BTreeMap::new();
        }
        requested
            .iter()
            .map(|address| (address.clone(), file_print(folder, address)))
            .collect()
    });
    let record = Record {
        saved: 0,
        files,
        elsewhere: prints.unwrap_or_default(),
        audits: typical.audits,
        result: TargetResult {
            form_factor: job.form_factor,
            runs: settings.runs,
            median,
            moved,
            warnings,
            problems: typical.problems,
            ..TargetResult::default()
        },
    };
    Ok((record, retried))
}

fn perform(job: &Job, settings: &Settings<'_>, worker: &mut Option<Worker>) -> Result<Done> {
    let store = settings
        .store
        .filter(|_| job.folder.is_some() || settings.lighthouse.headers.is_empty());
    let saved = store.and_then(|store| store.load(&job.key(store), job.folder.as_ref()));
    if let Some(record) = saved {
        return Ok(Done::Reused(Box::new(record.without_files())));
    }
    match measure(job, settings, worker) {
        Ok((record, retried)) => {
            if let Some(store) = store
                && let Err(error) = store.save(&job.key(store), record.clone())
            {
                progress(&format!(
                    "rasp audit: cannot keep the result of {}: {error:#}",
                    job.target
                ));
            }
            Ok(Done::Measured(Box::new(record.without_files()), retried))
        }
        Err(error) if error.downcast_ref::<std::io::Error>().is_some() => Err(error),
        Err(error) => Ok(Done::Failed(format!("{error:#}"))),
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
    let page = format!("{} [{}]", job.target, job.form_factor.name());
    let head = format!("rasp audit: {finished}/{total} {page}");
    match done {
        Done::Measured(record, retried) => {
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
            Done::Measured(record, _) => record,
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
        if let Some(message) = result
            .moved
            .as_deref()
            .and_then(|to| scored_another_page(&job.path, &job.url, to, settings.allow_redirects))
        {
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
    if let Some(store) = settings.store {
        jobs.iter()
            .filter(|job| job.folder.is_none())
            .for_each(|job| store.forget(&job.key(store)));
        store.tidy();
    }
    Ok(outcome)
}
