use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::UNIX_EPOCH;

use regex::Regex;
use serde::{Deserialize, Serialize};
use twox_hash::XxHash3_128;

use super::managed::Tool;
use super::{Found, Linter, actions, docker, kotlin, links, shell};
use crate::cache::{Lookup, Pending, ResultCache};

struct Policy {
    tools: Vec<&'static Tool>,
    java: bool,
    configs: &'static [&'static str],
    home_configs: &'static [&'static str],
    env_prefixes: &'static [&'static str],
    whole_run: bool,
}

fn policy(linter: Linter) -> Option<Policy> {
    match linter {
        Linter::Shellcheck => Some(Policy {
            tools: vec![&shell::SHELLCHECK],
            java: false,
            configs: &[".shellcheckrc", "shellcheckrc"],
            home_configs: &[".shellcheckrc", ".config/shellcheckrc"],
            env_prefixes: &["SHELLCHECK_"],
            whole_run: true,
        }),
        Linter::Hadolint => Some(Policy {
            tools: vec![&docker::HADOLINT],
            java: false,
            configs: &[".hadolint.yaml", ".hadolint.yml"],
            home_configs: &[
                ".config/hadolint.yaml",
                ".config/hadolint.yml",
                ".hadolint/hadolint.yaml",
                ".hadolint/hadolint.yml",
                "hadolint.yaml",
                "hadolint.yml",
            ],
            env_prefixes: &["HADOLINT_", "NO_COLOR"],
            whole_run: false,
        }),
        Linter::Ktlint => Some(Policy {
            tools: vec![&kotlin::KTLINT],
            java: true,
            configs: &[".editorconfig"],
            home_configs: &[],
            env_prefixes: &["KTLINT_"],
            whole_run: false,
        }),
        Linter::Actionlint => Some(Policy {
            tools: vec![&actions::ACTIONLINT, &shell::SHELLCHECK],
            java: false,
            configs: &[".shellcheckrc", "shellcheckrc"],
            home_configs: &[".shellcheckrc", ".config/shellcheckrc"],
            env_prefixes: &["SHELLCHECK_", "ACTIONLINT_"],
            whole_run: true,
        }),
        Linter::Lychee => Some(Policy {
            tools: vec![&links::LYCHEE],
            java: false,
            configs: &["lychee.toml", ".lycheeignore"],
            home_configs: &[],
            env_prefixes: &["LYCHEE_"],
            whole_run: false,
        }),
        _ => None,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
enum State {
    Missing,
    Dir,
    File,
    Content(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Dependency {
    path: PathBuf,
    content: bool,
    state: State,
}

impl Dependency {
    pub(crate) fn observe(path: PathBuf, content: bool) -> Self {
        let state = match std::fs::metadata(&path) {
            Err(_) => State::Missing,
            Ok(meta) if meta.is_dir() => State::Dir,
            Ok(_) if content => std::fs::read(&path).map_or(State::Missing, |bytes| {
                State::Content(format!("{:x}", XxHash3_128::oneshot(&bytes)))
            }),
            Ok(_) => State::File,
        };
        Self {
            path,
            content,
            state,
        }
    }

    fn holds(&self) -> bool {
        Self::observe(self.path.clone(), self.content).state == self.state
    }
}

#[derive(Default)]
pub(crate) struct Linted {
    pub(crate) found: Vec<Found>,
    pub(crate) deps: BTreeMap<String, Vec<Dependency>>,
}

impl From<Vec<Found>> for Linted {
    fn from(found: Vec<Found>) -> Self {
        Self {
            found,
            deps: BTreeMap::new(),
        }
    }
}

#[derive(Deserialize)]
struct Cached {
    found: Vec<Found>,
    deps: Vec<Dependency>,
}

#[derive(Serialize)]
struct CachedRef<'a> {
    found: Vec<&'a Found>,
    deps: &'a [Dependency],
}

pub(crate) struct Prepared {
    pub(crate) hits: Vec<Found>,
    pub(crate) misses: Vec<PathBuf>,
    pending: Vec<(String, Pending)>,
    known: BTreeSet<String>,
    results: Option<ResultCache>,
}

impl Prepared {
    pub(crate) const fn uncached(files: Vec<PathBuf>) -> Self {
        Self {
            hits: Vec::new(),
            misses: files,
            pending: Vec::new(),
            known: BTreeSet::new(),
            results: None,
        }
    }

    pub(crate) const fn caching(&self) -> bool {
        self.results.is_some()
    }

    pub(crate) fn finish(self, fresh: &Linted) {
        let Some(results) = self.results else {
            return;
        };
        let mut by_path: BTreeMap<String, Vec<&Found>> = self
            .pending
            .iter()
            .map(|(rel, _)| (rel.clone(), Vec::new()))
            .collect();
        for item in &fresh.found {
            if !self.known.contains(&item.path) {
                return;
            }
            if let Some(slot) = by_path.get_mut(&item.path) {
                slot.push(item);
            }
        }
        for (rel, pending) in self.pending {
            let found = by_path.remove(&rel).unwrap_or_default();
            let deps = fresh.deps.get(&rel).map_or(&[][..], Vec::as_slice);
            results.store(pending, &CachedRef { found, deps });
        }
        drop(results.save());
    }
}

pub(crate) fn prepare(
    root: &Path,
    linter: Linter,
    files: Vec<PathBuf>,
    settings: &str,
) -> Prepared {
    if crate::cache::disabled() {
        return Prepared::uncached(files);
    }
    let Some(policy) = policy(linter) else {
        return Prepared::uncached(files);
    };
    let Some(namespace) = namespace(root, linter, &policy, &files, settings) else {
        return Prepared::uncached(files);
    };
    let results = ResultCache::open(root, &format!("lint-{}", linter.tool()), namespace);
    if !results.enabled() {
        return Prepared::uncached(files);
    }
    let mut hits = Vec::new();
    let mut misses = Vec::new();
    let mut pending = Vec::new();
    let mut known = BTreeSet::new();
    for file in &files {
        let rel = crate::engine::relative(root, file);
        _ = known.insert(rel.clone());
        match results.lookup(file, &rel, |cached: &Cached| {
            cached.deps.iter().all(Dependency::holds)
        }) {
            Lookup::Hit(cached) => hits.extend(cached.found),
            Lookup::Miss(Some(mut miss)) => {
                miss.release_bytes();
                pending.push((rel, miss));
                misses.push(file.clone());
            }
            Lookup::Miss(None) => misses.push(file.clone()),
        }
    }
    if policy.whole_run && !misses.is_empty() {
        hits.clear();
        misses = files;
    }
    Prepared {
        hits,
        misses,
        pending,
        known,
        results: Some(results),
    }
}

fn identity(tool: &Tool) -> Option<String> {
    let path = std::env::var_os(tool.env)
        .map(PathBuf::from)
        .or_else(|| tool.installed_path().ok())?;
    stamp(&path)
}

fn stamp(path: &Path) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    let modified = meta
        .modified()
        .ok()?
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_nanos();
    Some(format!("{}:{}:{modified}", path.display(), meta.len()))
}

fn namespace(
    root: &Path,
    linter: Linter,
    policy: &Policy,
    files: &[PathBuf],
    settings: &str,
) -> Option<u128> {
    let mut parts = vec![settings.to_owned()];
    for tool in &policy.tools {
        parts.push(identity(tool)?);
    }
    if policy.java {
        parts.push(stamp(kotlin::java()?)?);
    }
    let mut candidates = BTreeSet::new();
    for file in files {
        let absolute = std::path::absolute(file).ok()?;
        for dir in absolute.ancestors().skip(1) {
            candidates.extend(policy.configs.iter().map(|name| dir.join(name)));
        }
    }
    if let Some(home) = std::env::home_dir() {
        candidates.extend(policy.home_configs.iter().map(|name| home.join(name)));
    }
    if let Some(config) = std::env::var_os("XDG_CONFIG_HOME") {
        candidates.extend(
            policy
                .home_configs
                .iter()
                .filter_map(|name| name.strip_prefix(".config/"))
                .map(|name| PathBuf::from(&config).join(name)),
        );
    }
    if policy.whole_run {
        candidates.extend(files.iter().cloned());
    }
    if linter == Linter::Actionlint {
        candidates.extend(local_references(root, files));
        candidates.extend(
            ["actionlint.yaml", "actionlint.yml"]
                .iter()
                .map(|name| root.join(".github").join(name)),
        );
    }
    for candidate in candidates {
        if let Ok(bytes) = std::fs::read(&candidate) {
            if reads_outside_inputs(&candidate, &bytes) {
                return None;
            }
            parts.push(format!(
                "{}={:x}",
                candidate.display(),
                XxHash3_128::oneshot(&bytes)
            ));
        }
    }
    let mut env: Vec<String> = std::env::vars()
        .filter(|(key, _)| {
            policy
                .env_prefixes
                .iter()
                .any(|prefix| key.starts_with(prefix))
        })
        .map(|(key, value)| format!("{key}={value}"))
        .collect();
    env.sort();
    parts.extend(env);
    let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
    Some(crate::cache::namespace(
        &format!("lint-{}", linter.tool()),
        &parts,
    ))
}

fn reads_outside_inputs(path: &Path, bytes: &[u8]) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.ends_with("shellcheckrc"))
        && String::from_utf8_lossy(bytes).contains("external-sources")
}

#[expect(
    clippy::expect_used,
    reason = "the pattern is a constant exercised by the tests"
)]
fn uses_pattern() -> Regex {
    Regex::new(r##"uses:\s*['"]?(\./[^\s'"#]+)"##).expect("uses pattern compiles")
}

fn local_references(root: &Path, files: &[PathBuf]) -> Vec<PathBuf> {
    static USES: LazyLock<Regex> = LazyLock::new(uses_pattern);
    let mut found = Vec::new();
    for file in files {
        let Ok(text) = std::fs::read_to_string(file) else {
            continue;
        };
        for capture in USES.captures_iter(&text) {
            let Some(target) = capture.get(1) else {
                continue;
            };
            let target = root.join(target.as_str());
            found.extend(
                ["action.yml", "action.yaml"]
                    .iter()
                    .map(|name| target.join(name)),
            );
            found.push(target);
        }
    }
    found
}
