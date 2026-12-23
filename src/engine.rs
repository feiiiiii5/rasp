mod path_order;
mod tracked;
mod walk;

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use anyhow::Result;
use globset::GlobSet;
use rayon::prelude::*;
use regex::Regex;

use crate::cache::{self, Computed, FileState, ResultCache};
use crate::config::{self, Config, RuleSetting};
use crate::diagnostic::{Diagnostic, Finding, Fix, LineIndex, Severity};
use crate::jvm_package::is_jvm_package;
use crate::lang::Lang;
use crate::rules::{self, CATALOG, FileCtx, Options};
use walk::Walk;

pub(crate) const DEFAULT_EXCLUDES: &[&str] = &[
    "node_modules",
    "target",
    "dist",
    "build",
    "out",
    ".next",
    ".nuxt",
    ".svelte-kit",
    ".turbo",
    ".vercel",
    ".output",
    "coverage",
    "__pycache__",
    ".venv",
    "venv",
    "site-packages",
    ".mypy_cache",
    ".ruff_cache",
    ".pytest_cache",
    ".tox",
    ".git",
    ".terraform",
    ".gradle",
    "Pods",
    ".expo",
    ".astro",
    ".cache",
    ".parcel-cache",
    "storybook-static",
    "bower_components",
];

pub(crate) const VENDORED: &[&str] =
    &["vendor", "Vendor", "third_party", "third-party", "external"];

const SKIPPED_NAMES: &[&str] = &[
    "package-lock.json",
    "pnpm-lock.yaml",
    "yarn.lock",
    "bun.lock",
    "bun.lockb",
    "Cargo.lock",
    "poetry.lock",
    "uv.lock",
    "Pipfile.lock",
    "go.sum",
    "composer.lock",
    "Gemfile.lock",
    "flake.lock",
    ".terraform.lock.hcl",
    "npm-shrinkwrap.json",
];

const BINARY_EXTENSIONS: &[&str] = &[
    "png", "jpg", "jpeg", "gif", "webp", "avif", "ico", "bmp", "tiff", "psd", "pdf", "zip", "gz",
    "tgz", "bz2", "xz", "7z", "rar", "jar", "war", "woff", "woff2", "ttf", "otf", "eot", "mp3",
    "mp4", "mov", "webm", "wav", "ogg", "flac", "exe", "dll", "so", "dylib", "a", "o", "class",
    "pyc", "wasm", "bin", "dat", "db", "sqlite", "sqlite3", "parquet", "avro", "npy", "pkl", "pt",
    "onnx", "glb", "gltf", "fbx", "blend", "heic", "mkv", "lockb", "snap", "keystore",
];

const ENCRYPTED_EXTENSIONS: &[&str] = &["enc", "encrypted", "gpg", "pgp", "age"];

#[derive(Debug)]
pub(crate) struct Request<'a> {
    pub(crate) root: &'a Path,
    pub(crate) config: &'a Config,
    pub(crate) paths: Vec<PathBuf>,
    pub(crate) only: Option<HashSet<PathBuf>>,
    pub(crate) fix: bool,
    pub(crate) rule_filter: Vec<String>,
}

impl Request<'_> {
    pub(crate) fn within(&self) -> Option<Vec<PathBuf>> {
        let within: Vec<PathBuf> = self.only.iter().flatten().cloned().collect();
        (self.only.is_none() || !within.is_empty()).then_some(within)
    }
}

#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct Outcome {
    pub(crate) diagnostics: Vec<Diagnostic>,
    pub(crate) files_checked: usize,
    pub(crate) files_fixed: usize,
    pub(crate) fixes_applied: usize,
    pub(crate) duration: Duration,
    #[serde(default)]
    pub(crate) notes: Vec<String>,
    #[serde(default)]
    pub(crate) failed: Vec<ToolFailure>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Problem {
    NotInstalled,
    Failed,
    FileFailed,
    FixFailed,
    Unsaved,
}

#[derive(Debug)]
pub(crate) struct Unsaved {
    path: PathBuf,
    reason: std::io::Error,
}

impl Unsaved {
    pub(crate) fn new(path: &Path, reason: std::io::Error) -> Self {
        Self {
            path: path.to_path_buf(),
            reason,
        }
    }
}

impl std::fmt::Display for Unsaved {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "cannot write {}: {}", self.path.display(), self.reason)
    }
}

impl std::error::Error for Unsaved {}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct ToolFailure {
    pub(crate) tool: String,
    pub(crate) problem: Problem,
    pub(crate) message: String,
}

impl ToolFailure {
    pub(crate) fn new(tool: &str, error: &anyhow::Error) -> Self {
        let missing = error.downcast_ref::<crate::tools::managed::NotInstalled>();
        Self {
            tool: missing.map_or(tool, |missing| missing.tool).to_owned(),
            problem: if missing.is_some() {
                Problem::NotInstalled
            } else if error.downcast_ref::<crate::tools::FileFailure>().is_some() {
                Problem::FileFailed
            } else if error.is::<crate::tools::FixFailure>() || crate::tools::is_refused_fix(error)
            {
                Problem::FixFailed
            } else if error.downcast_ref::<Unsaved>().is_some() {
                Problem::Unsaved
            } else {
                Problem::Failed
            },
            message: format!("{error:#}"),
        }
    }
}

pub(crate) fn describe(failures: &[ToolFailure]) -> String {
    let mut parts = Vec::new();
    for (problem, phrase) in [
        (Problem::NotInstalled, "could not be installed"),
        (Problem::Failed, "could not run"),
        (Problem::FileFailed, "could not lint every file"),
        (Problem::FixFailed, "could not fix every file"),
        (Problem::Unsaved, "could not save every fix"),
    ] {
        let mut tools: Vec<&str> = failures
            .iter()
            .filter(|failure| failure.problem == problem)
            .map(|failure| failure.tool.as_str())
            .collect();
        tools.sort_unstable();
        tools.dedup();
        if let Some((last, rest)) = tools.split_last() {
            let names = if rest.is_empty() {
                (*last).to_owned()
            } else {
                format!("{} and {last}", rest.join(", "))
            };
            parts.push(format!("{names} {phrase}"));
        }
    }
    parts.join("; ")
}

impl Outcome {
    pub(crate) fn count(&self, severity: Severity) -> usize {
        self.diagnostics
            .iter()
            .filter(|d| d.severity == severity)
            .count()
    }

    pub(crate) fn files_with_problems(&self) -> usize {
        self.diagnostics
            .iter()
            .map(|d| d.path.as_str())
            .collect::<BTreeSet<_>>()
            .len()
    }
}

#[derive(Debug)]
struct CustomCompiled {
    id: String,
    regex: Regex,
    message: String,
    files: Option<GlobSet>,
    level: Severity,
    replace: Option<String>,
}

fn option_tables(rules: &BTreeMap<String, RuleSetting>) -> BTreeMap<String, toml::Table> {
    rules
        .iter()
        .filter_map(|(rule, setting)| {
            setting
                .options()
                .filter(|options| !options.is_empty())
                .map(|options| (rule.clone(), options.clone()))
        })
        .collect()
}

#[derive(Debug)]
struct OverrideCompiled {
    files: GlobSet,
    rules: BTreeMap<String, Severity>,
    options: BTreeMap<String, toml::Table>,
}

#[derive(Debug)]
pub(crate) struct Plan {
    levels: BTreeMap<&'static str, Severity>,
    engine_levels: BTreeMap<String, Severity>,
    rule_filter: Vec<String>,
    overrides: Vec<OverrideCompiled>,
    custom: Vec<CustomCompiled>,
    options: Arc<Options>,
    base_options: BTreeMap<String, toml::Table>,
    file_options: Mutex<HashMap<Vec<usize>, Arc<Options>>>,
}

impl Plan {
    pub(crate) fn new(config: &Config, rule_filter: &[String]) -> Result<Self> {
        let custom_ids: Vec<&str> = config.custom.iter().map(|c| c.id.as_str()).collect();
        rules::check_ids(rule_filter, "", &custom_ids)?;
        let mut levels = BTreeMap::new();
        for meta in CATALOG {
            let level = if rule_filter.is_empty() {
                rules::base_level(config, meta)
            } else if rule_filter.iter().any(|r| r == meta.id) {
                match rules::base_level(config, meta) {
                    Severity::Off => meta.strict,
                    level => level,
                }
            } else {
                Severity::Off
            };
            _ = levels.insert(meta.id, level);
        }
        let overrides = config
            .overrides
            .iter()
            .map(|o| {
                Ok(OverrideCompiled {
                    files: config::globset(&o.files)?,
                    rules: o
                        .rules
                        .iter()
                        .filter_map(|(k, v)| v.level().map(|l| (k.clone(), l)))
                        .collect(),
                    options: option_tables(&o.rules),
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let custom = config
            .custom
            .iter()
            .filter(|c| rule_filter.is_empty() || rule_filter.contains(&c.id))
            .map(|c| {
                Ok(CustomCompiled {
                    id: c.id.clone(),
                    regex: Regex::new(&c.pattern)?,
                    message: c.message.clone(),
                    files: if c.files.is_empty() {
                        None
                    } else {
                        Some(config::globset(&c.files)?)
                    },
                    level: config
                        .setting(&c.id)
                        .and_then(RuleSetting::level)
                        .unwrap_or(c.level),
                    replace: c.replace.clone(),
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let engine_levels = config
            .rules
            .iter()
            .filter(|(id, _)| rules::meta(id).is_none())
            .filter_map(|(id, setting)| setting.level().map(|level| (id.clone(), level)))
            .collect();
        Ok(Self {
            levels,
            engine_levels,
            rule_filter: rule_filter.to_vec(),
            overrides,
            custom,
            options: Arc::new(Options::from_config(config)),
            base_options: option_tables(&config.rules),
            file_options: Mutex::new(HashMap::new()),
        })
    }

    fn options_for(&self, overrides: &[(usize, &OverrideCompiled)]) -> Cow<'_, Arc<Options>> {
        let matched: Vec<usize> = overrides
            .iter()
            .filter(|(_, o)| !o.options.is_empty())
            .map(|(index, _)| *index)
            .collect();
        if matched.is_empty() {
            return Cow::Borrowed(&self.options);
        }
        let mut cache = self
            .file_options
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        Cow::Owned(Arc::clone(cache.entry(matched).or_insert_with_key(
            |matched| {
                let mut tables = self.base_options.clone();
                for o in matched
                    .iter()
                    .filter_map(|index| self.overrides.get(*index))
                {
                    for (rule, options) in &o.options {
                        tables
                            .entry(rule.clone())
                            .or_default()
                            .extend(options.iter().map(|(k, v)| (k.clone(), v.clone())));
                    }
                }
                Arc::new(Options::from_tables(|rule| tables.get(rule)))
            },
        )))
    }

    fn level(&self, rule: &str, path: &str) -> Severity {
        self.for_file(path).level(rule)
    }

    fn for_file(&self, path: &str) -> FilePlan<'_> {
        let overrides: Vec<_> = self
            .overrides
            .iter()
            .enumerate()
            .filter(|(_, o)| o.files.is_match(path))
            .collect();
        FilePlan {
            plan: self,
            options: self.options_for(&overrides),
            overrides,
        }
    }

    pub(crate) fn engine_level(&self, rule: &str, path: &str) -> Severity {
        let family = rule.split_once('/').map_or(rule, |(family, _)| family);
        let keys = [rule, family];
        if !self.rule_filter.is_empty()
            && !self.rule_filter.iter().any(|r| keys.contains(&r.as_str()))
        {
            return Severity::Off;
        }
        let mut level = keys
            .iter()
            .find_map(|key| self.engine_levels.get(*key).copied())
            .unwrap_or(Severity::Error);
        for o in &self.overrides {
            if let Some(l) = keys.iter().find_map(|key| o.rules.get(*key))
                && o.files.is_match(path)
            {
                level = *l;
            }
        }
        level
    }
}

struct FilePlan<'a> {
    plan: &'a Plan,
    overrides: Vec<(usize, &'a OverrideCompiled)>,
    options: Cow<'a, Arc<Options>>,
}

impl FilePlan<'_> {
    fn overridden(&self, rule: &str, base: Severity) -> Severity {
        self.overrides
            .iter()
            .rev()
            .find_map(|(_, o)| o.rules.get(rule).copied())
            .unwrap_or(base)
    }

    fn level(&self, rule: &str) -> Severity {
        let base = self.plan.levels.get(rule).copied();
        self.overridden(rule, base.unwrap_or(Severity::Off))
    }
}

pub(crate) fn collect_files(
    root: &Path,
    paths: &[PathBuf],
    config: &Config,
) -> Result<Vec<PathBuf>> {
    collect_within(root, paths, &[], config)
}

fn collect_within(
    root: &Path,
    paths: &[PathBuf],
    within: &[PathBuf],
    config: &Config,
) -> Result<Vec<PathBuf>> {
    let starts: Vec<PathBuf> = if paths.is_empty() {
        vec![root.to_path_buf()]
    } else {
        paths.to_vec()
    };
    let entries = walk_with(&starts, within, true, true, config.files.vendored);
    kept_files(root, entries, config)
}

pub(crate) fn kept_files(
    root: &Path,
    entries: Vec<WalkEntry>,
    config: &Config,
) -> Result<Vec<PathBuf>> {
    let excludes = config::globset(&config.files.exclude)?;
    let cache = cache::dir_inside(root);
    let kept = |path: &PathBuf| {
        if excludes.is_empty() && cache.is_none() {
            return true;
        }
        let rel = relative(root, path);
        !excludes.is_match(&rel)
            && !cache.as_deref().is_some_and(|dir| {
                rel.strip_prefix(dir)
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
            })
    };
    let files = entries.into_iter().filter(|entry| !entry.is_dir);
    let mut files: Vec<PathBuf> = if rayon::current_thread_index().is_some() {
        let files: Vec<PathBuf> = files.map(|entry| entry.path).collect();
        files.into_par_iter().filter(kept).collect()
    } else {
        files.map(|entry| entry.path).filter(kept).collect()
    };
    path_order::sort(&mut files);
    files.dedup();
    Ok(files)
}

#[derive(Debug)]
pub(crate) struct WalkEntry {
    pub(crate) path: PathBuf,
    pub(crate) is_dir: bool,
}

const OUTPUT_DIRS: &[&str] = &["build", "dist", "out", "target", "coverage"];

pub(crate) fn is_excluded_dir(start: &Path, dir: &Path) -> bool {
    is_pruned_dir(start, dir, false)
}

fn is_pruned_dir(start: &Path, dir: &Path, vendored: bool) -> bool {
    is_pruned_name(start, dir, vendored) || walk::is_virtualenv(dir)
}

fn is_pruned_name(start: &Path, dir: &Path, vendored: bool) -> bool {
    dir.file_name().is_some_and(|name| {
        let name = name.to_string_lossy();
        (DEFAULT_EXCLUDES.contains(&name.as_ref())
            && !(OUTPUT_DIRS.contains(&name.as_ref())
                && (in_source_tree(start, dir)
                    || is_jvm_package(dir)
                    || dir.join("__init__.py").is_file()))
            && !(matches!(name.as_ref(), "out" | "target" | "coverage")
                && holds_tracked_sources(dir))
            && !(name == "build" && !is_package_output(dir) && tracked::is_tracked(dir)))
            || (!vendored && is_vendored(dir))
    })
}

pub(crate) fn may_be_ignored(top: &Path, file: &Path, vendored: bool) -> bool {
    let folders = file.ancestors().skip(1);
    let pruned = folders
        .clone()
        .take_while(|dir| *dir != top)
        .any(|dir| is_pruned_dir(top, dir, vendored));
    pruned
        || folders
            .flat_map(|dir| {
                let above = dir != top && top.starts_with(dir);
                [
                    Some(".ignore"),
                    Some(".raspignore"),
                    above.then_some(".gitignore"),
                ]
                .into_iter()
                .flatten()
                .map(|name| dir.join(name))
            })
            .any(|rules| {
                ignore::gitignore::Gitignore::new(rules)
                    .0
                    .matched_path_or_any_parents(file, false)
                    .is_ignore()
            })
}

pub(crate) fn is_vendored(dir: &Path) -> bool {
    dir.file_name()
        .is_some_and(|name| VENDORED.contains(&name.to_string_lossy().as_ref()))
        && !is_jvm_package(dir)
}

fn in_source_tree(start: &Path, dir: &Path) -> bool {
    let (Ok(start), Ok(dir)) = (std::path::absolute(start), std::path::absolute(dir)) else {
        return false;
    };
    let top = dir
        .ancestors()
        .skip(1)
        .find(|ancestor| ancestor.join(".git").exists())
        .unwrap_or(&start);
    dir.strip_prefix(top)
        .ok()
        .and_then(Path::parent)
        .is_some_and(|inside| inside.components().any(|part| part.as_os_str() == "src"))
}

fn holds_tracked_sources(dir: &Path) -> bool {
    !dir.with_file_name("package.json").is_file() && tracked::is_tracked(dir)
}

fn is_package_output(dir: &Path) -> bool {
    fn names_build(value: &serde_json::Value) -> bool {
        match value {
            serde_json::Value::String(text) => {
                let text = text
                    .strip_prefix("./")
                    .or_else(|| text.strip_prefix('/'))
                    .unwrap_or(text);
                text == "build" || text.starts_with("build/")
            }
            serde_json::Value::Array(items) => items.iter().any(names_build),
            serde_json::Value::Object(map) => map.values().any(names_build),
            _ => false,
        }
    }
    read_text(dir.with_file_name("package.json"))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .is_some_and(|manifest: serde_json::Value| {
            [
                "main", "module", "browser", "types", "typings", "exports", "files", "bin",
            ]
            .iter()
            .filter_map(|key| manifest.get(key))
            .any(names_build)
        })
}

pub(crate) fn walk(starts: &[PathBuf], include_hidden: bool) -> Vec<WalkEntry> {
    walk_with(starts, &[], include_hidden, true, false)
}

#[derive(Debug, Clone, Copy)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "typos has one independent key for each rule"
)]
pub(crate) struct IgnoreRules {
    pub(crate) hidden: bool,
    pub(crate) dot_ignore: bool,
    pub(crate) git: bool,
    pub(crate) parents: bool,
}

pub(crate) fn walk_with(
    starts: &[PathBuf],
    within: &[PathBuf],
    include_hidden: bool,
    raspignore: bool,
    vendored: bool,
) -> Vec<WalkEntry> {
    let rules = IgnoreRules {
        hidden: !include_hidden,
        dot_ignore: true,
        git: true,
        parents: true,
    };
    walk_by(starts, within, rules, raspignore, vendored)
}

pub(crate) fn walk_by(
    starts: &[PathBuf],
    within: &[PathBuf],
    rules: IgnoreRules,
    raspignore: bool,
    vendored: bool,
) -> Vec<WalkEntry> {
    let scope = Scope::new(within);
    let mut found = Vec::new();
    for start in starts {
        match std::fs::metadata(start) {
            Ok(meta) if meta.is_dir() => {}
            Ok(meta) => {
                if is_regular_file(meta.file_type()) {
                    found.push(WalkEntry {
                        path: start.clone(),
                        is_dir: false,
                    });
                }
                continue;
            }
            Err(error) => {
                crate::skipped::report(start, &error);
                continue;
            }
        }
        let walk = Walk {
            start,
            rules,
            raspignore,
            wants: &|path| scope.holds(path),
            enters: &|dir| !is_pruned_name(start, dir, vendored),
        };
        found.append(&mut walk.run());
    }
    found
}

struct Scope<'a> {
    targets: HashSet<&'a Path>,
    leading_there: HashSet<&'a Path>,
}

impl<'a> Scope<'a> {
    fn new(within: &'a [PathBuf]) -> Self {
        Self {
            targets: within.iter().map(PathBuf::as_path).collect(),
            leading_there: within
                .iter()
                .flat_map(|target| target.ancestors())
                .collect(),
        }
    }

    fn holds(&self, path: &Path) -> bool {
        self.targets.is_empty()
            || self.leading_there.contains(path)
            || path.ancestors().any(|above| self.targets.contains(above))
    }
}

#[expect(
    clippy::filetype_is_file,
    reason = "only regular files are read so FIFOs and sockets never block the walk"
)]
fn is_regular_file(file_type: std::fs::FileType) -> bool {
    file_type.is_file()
}

pub(crate) fn relative(root: &Path, path: &Path) -> String {
    let rel = path
        .strip_prefix(root)
        .or_else(|_| dunce::simplified(path).strip_prefix(dunce::simplified(root)))
        .unwrap_or(path);
    let text = rel.to_string_lossy();
    if std::path::MAIN_SEPARATOR == '/' {
        text.into_owned()
    } else {
        text.replace(std::path::MAIN_SEPARATOR, "/")
    }
}

pub(crate) fn skip_by_name(rel: &str) -> bool {
    let name = rel.rsplit('/').next().unwrap_or(rel);
    if SKIPPED_NAMES.contains(&name) {
        return true;
    }
    let lower = name.to_ascii_lowercase();
    if lower.contains(".min.")
        || Path::new(&lower)
            .extension()
            .is_some_and(|ext| ext == "map" || ext == "snap")
    {
        return true;
    }
    is_encrypted(&lower)
        || lower
            .rsplit_once('.')
            .is_some_and(|(_, ext)| BINARY_EXTENSIONS.contains(&ext))
}

pub(crate) fn is_encrypted(rel: &str) -> bool {
    rel.rsplit_once('.').is_some_and(|(_, ext)| {
        ENCRYPTED_EXTENSIONS
            .iter()
            .any(|known| ext.eq_ignore_ascii_case(known))
    })
}

pub(crate) fn select_files(request: &Request<'_>) -> Result<Vec<PathBuf>> {
    let Some(within) = request.within() else {
        return kept_files(request.root, Vec::new(), request.config);
    };
    let mut files = collect_within(request.root, &request.paths, &within, request.config)?;
    if let Some(only) = &request.only {
        files.retain(|path| only.contains(path));
    }
    Ok(files)
}

pub(crate) fn read_text(path: impl AsRef<Path>) -> std::io::Result<String> {
    let mut text = std::fs::read_to_string(path)?;
    if text.starts_with('\u{feff}') {
        text.replace_range(..'\u{feff}'.len_utf8(), "");
    }
    Ok(text)
}

pub(crate) fn overwrite(
    path: &Path,
    read: impl AsRef<[u8]>,
    updated: impl AsRef<[u8]>,
) -> std::io::Result<()> {
    if std::fs::read(path)? != read.as_ref() {
        return Err(std::io::Error::other(
            "the file changed while rasp was running, so it was left alone; run rasp again",
        ));
    }
    crate::write::replace(path, updated)
}

pub(crate) fn read_source(path: &Path, rel: &str) -> Option<String> {
    if skip_by_name(rel) {
        return None;
    }
    decode(read_bytes(path)?)
}

pub(crate) fn read_bytes(path: &Path) -> Option<Vec<u8>> {
    std::fs::read(path)
        .map_err(|error| crate::skipped::read_error(path, &error))
        .ok()
}

pub(crate) fn decode(bytes: Vec<u8>) -> Option<String> {
    let probe = bytes.get(..bytes.len().min(8192)).unwrap_or(&[]);
    if memchr::memchr(0, probe).is_some() {
        return None;
    }
    String::from_utf8(bytes).ok()
}

pub(crate) fn result_cache(request: &Request<'_>, tool: &str) -> ResultCache {
    let namespace = cache::namespace(
        tool,
        &[
            &format!("{:?}", request.config),
            &request.rule_filter.join("\n"),
        ],
    );
    ResultCache::open(request.root, tool, namespace)
}

const STATES_AT_ONCE: usize = 256;

pub(crate) fn run(request: &Request<'_>, progress: &(dyn Fn(usize) + Sync)) -> Result<Outcome> {
    let started = Instant::now();
    let plan = Plan::new(request.config, &request.rule_filter)?;
    let results = result_cache(request, "check");
    let whole_project = request.paths.is_empty() && request.only.is_none();
    let ((), files) = rayon::join(
        || {
            if whole_project {
                results.preload();
            }
        },
        || select_files(request),
    );
    let files = files?;
    let checked = AtomicUsize::new(0);
    let fixed_files = AtomicUsize::new(0);
    let fixes_applied = AtomicUsize::new(0);
    let unsaved = Mutex::new(Vec::new());
    let mut diagnostics: Vec<Diagnostic> = files
        .par_chunk_by(|a, b| a.parent() == b.parent())
        .flat_map(|files| files.par_chunks(STATES_AT_ONCE))
        .flat_map(|files| files.par_iter().zip(cache::states(files)))
        .flat_map_iter(|(path, state)| {
            let rel = relative(request.root, path);
            let result = cached_check(&results, (path, state), &rel, &plan, request.fix);
            let done = checked.fetch_add(1, Ordering::Relaxed) + 1;
            if done.is_multiple_of(64) {
                progress(done);
            }
            match result {
                Some(file) => {
                    if file.fixes > 0 {
                        _ = fixed_files.fetch_add(1, Ordering::Relaxed);
                        _ = fixes_applied.fetch_add(file.fixes, Ordering::Relaxed);
                    }
                    if let Some(error) = file.unsaved {
                        unsaved
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner)
                            .push(ToolFailure::new("check", &error.into()));
                    }
                    file.diagnostics
                }
                None => Vec::new(),
            }
        })
        .collect();
    diagnostics.extend(lockfile_conflicts(request.root, &files, &plan));
    diagnostics.sort();
    progress(files.len());
    Ok(Outcome {
        notes: Vec::new(),
        failed: unsaved.into_inner().unwrap_or_else(PoisonError::into_inner),
        diagnostics,
        files_checked: files.len(),
        files_fixed: fixed_files.into_inner(),
        fixes_applied: fixes_applied.into_inner(),
        duration: started.elapsed(),
    })
}

#[derive(Debug)]
struct FileResult {
    diagnostics: Vec<Diagnostic>,
    fixes: usize,
    unsaved: Option<Unsaved>,
}

fn cached_check(
    results: &ResultCache,
    (path, state): (&Path, std::io::Result<FileState>),
    rel: &str,
    plan: &Plan,
    fix: bool,
) -> Option<FileResult> {
    if skip_by_name(rel) {
        return None;
    }
    let state = state
        .map_err(|error| crate::skipped::read_error(path, &error))
        .ok()?;
    let file = plan.for_file(rel);
    let found = if state.len > file.options.max_bytes {
        file.oversized(rel, state.len)
    } else {
        results.get_or_compute_known(path, rel, &state, |bytes| {
            Some(Computed::keep(
                bytes
                    .and_then(decode)
                    .map_or_else(Vec::new, |text| file.check(rel, &text)),
            ))
        })?
    };
    if fix
        && found.iter().any(|d| d.fixable)
        && let Some(fixed) = file.fix(path, rel)
    {
        return Some(fixed);
    }
    Some(FileResult {
        diagnostics: found,
        fixes: 0,
        unsaved: None,
    })
}

impl FilePlan<'_> {
    fn oversized(&self, rel: &str, len: u64) -> Vec<Diagnostic> {
        let severity = self.level("max-file-size");
        if severity == Severity::Off {
            return Vec::new();
        }
        vec![Diagnostic {
            rule: "max-file-size".to_owned(),
            severity,
            path: rel.to_owned(),
            line: 1,
            column: 1,
            end_line: 1,
            end_column: 1,
            message: format!("{len} bytes, budget is {}", self.options.max_bytes),
            source: None,
            fixable: false,
        }]
    }

    fn check(&self, rel: &str, text: &str) -> Vec<Diagnostic> {
        to_diagnostics(rel, text, self.analyze(rel, text, Lang::detect(rel)))
    }

    fn fix(&self, path: &Path, rel: &str) -> Option<FileResult> {
        let text = decode(read_bytes(path)?)?;
        let found = self.analyze(rel, &text, Lang::detect(rel));
        let edits = wanted_fixes(&text, &found);
        let fixes = edits.len();
        let mut unsaved = None;
        if fixes > 0
            && let Some(updated) = apply_fixes(&text, edits)
        {
            match overwrite(path, &text, &updated) {
                Ok(()) => {
                    return Some(FileResult {
                        diagnostics: self.check(rel, &updated),
                        fixes,
                        unsaved,
                    });
                }
                Err(error) => unsaved = Some(Unsaved::new(path, error)),
            }
        }
        Some(FileResult {
            diagnostics: to_diagnostics(rel, &text, found),
            fixes: 0,
            unsaved,
        })
    }
}

pub(crate) fn wanted_fixes(text: &str, found: &[(String, Severity, Finding)]) -> Vec<Fix> {
    let index = LineIndex::new(text);
    let suppressed = suppressions(text, &index);
    let names = names(&suppressed);
    found
        .iter()
        .filter_map(|(rule, _, finding)| Some((rule, finding, finding.fix.as_ref()?)))
        .filter(|(rule, finding, fix)| {
            !is_suppressed(&suppressed, index.line_of(finding.start) + 1, rule)
                && !changes_a_name(&names, fix)
        })
        .map(|(_, _, fix)| fix.clone())
        .collect()
}

pub(crate) fn to_diagnostics(
    rel: &str,
    text: &str,
    found: Vec<(String, Severity, Finding)>,
) -> Vec<Diagnostic> {
    if found.is_empty() {
        return Vec::new();
    }
    let index = LineIndex::new(text);
    let suppressed = suppressions(text, &index);
    let names = names(&suppressed);
    let mut diagnostics = Vec::with_capacity(found.len());
    let mut shown = (0, String::new());
    let mut positions = index.positions(text);
    for (rule, severity, finding) in found {
        let (line, column) = positions.at(finding.start);
        let (end_line, end_column) = positions.at(finding.end);
        if is_suppressed(&suppressed, line, &rule) {
            continue;
        }
        if shown.0 != line {
            let source = rules::mask_secrets(index.line_text(text, line));
            shown = (line, source.chars().take(240).collect());
        }
        diagnostics.push(Diagnostic {
            fixable: finding.fix.is_some_and(|fix| !changes_a_name(&names, &fix)),
            rule,
            severity,
            path: rel.to_owned(),
            line,
            column,
            end_line,
            end_column,
            message: finding.message,
            source: Some(shown.1.clone()),
        });
    }
    diagnostics
}

impl FilePlan<'_> {
    fn analyze(&self, rel: &str, text: &str, lang: Lang) -> Vec<(String, Severity, Finding)> {
        let ctx = FileCtx {
            path: rel,
            text,
            lang,
        };
        let mut out: Vec<(String, Severity, Finding)> = Vec::new();
        let mut run = |id: &'static str, check: &dyn Fn(&mut Vec<Finding>)| {
            let level = self.level(id);
            if level == Severity::Off {
                return;
            }
            let mut findings = Vec::new();
            check(&mut findings);
            out.extend(findings.into_iter().map(|f| (id.to_owned(), level, f)));
        };
        let options = &*self.options;
        run("no-em-dash", &|o| rules::no_em_dash(&ctx, o));
        run("no-comments", &|o| rules::no_comments(&ctx, options, o));
        run("secrets", &|o| rules::secrets(&ctx, o));
        run("conflict-markers", &|o| rules::conflict_markers(&ctx, o));
        run("invisible-unicode", &|o| rules::invisible_unicode(&ctx, o));
        run("no-smart-quotes", &|o| rules::no_smart_quotes(&ctx, o));
        run("debug-leftovers", &|o| {
            rules::debug_leftovers(&ctx, options, o);
        });
        run("trailing-whitespace", &|o| {
            rules::trailing_whitespace(&ctx, o);
        });
        run("final-newline", &|o| rules::final_newline(&ctx, o));
        run("no-crlf", &|o| rules::no_crlf(&ctx, o));
        run("todo-comments", &|o| rules::todo_comments(&ctx, o));
        if lang == Lang::Json {
            run("json-syntax", &|o| rules::json_syntax(&ctx, o));
        }
        if lang == Lang::Toml {
            run("toml-syntax", &|o| rules::toml_syntax(&ctx, o));
        }
        run("max-lines", &|o| {
            rules::max_lines(
                &ctx,
                options,
                memchr::memchr_iter(b'\n', text.as_bytes()).count() + 1,
                o,
            );
        });
        for custom in &self.plan.custom {
            let skipped = custom.files.as_ref().map_or_else(
                || {
                    let name = rel.rsplit('/').next().unwrap_or(rel);
                    config::is_config_name(name, cfg!(any(target_os = "macos", windows)))
                },
                |set| !set.is_match(rel),
            );
            if skipped {
                continue;
            }
            let level = self.overridden(&custom.id, custom.level);
            if level == Severity::Off {
                continue;
            }
            for found in custom.regex.find_iter(text) {
                let mut finding = Finding::new(found.start(), found.end(), custom.message.clone());
                if let Some(replace) = &custom.replace {
                    let replacement = custom
                        .regex
                        .replace(found.as_str(), replace.as_str())
                        .into_owned();
                    finding = finding.with_fix(replacement);
                }
                out.push((format!("custom/{}", custom.id), level, finding));
            }
        }
        out
    }
}

pub(crate) fn preview_fix(path: &Path, rel: &str, plan: &Plan) -> Option<(String, String)> {
    if skip_by_name(rel) {
        return None;
    }
    let text = std::fs::read_to_string(path).ok()?;
    let found = plan.for_file(rel).analyze(rel, &text, Lang::detect(rel));
    let edits = wanted_fixes(&text, &found);
    if edits.is_empty() {
        return None;
    }
    let updated = apply_fixes(&text, edits)?;
    Some((text, updated))
}

pub(crate) fn apply_fixes(text: &str, mut edits: Vec<Fix>) -> Option<String> {
    edits.sort_by(|a, b| b.start.cmp(&a.start).then(b.end.cmp(&a.end)));
    let mut result = text.to_owned();
    let mut floor = usize::MAX;
    for edit in edits {
        if edit.end > floor
            || edit.start > edit.end
            || !result.is_char_boundary(edit.start)
            || !result.is_char_boundary(edit.end)
        {
            continue;
        }
        result.replace_range(edit.start..edit.end, &edit.replacement);
        floor = edit.start;
    }
    (result != text).then_some(result)
}

#[derive(Debug)]
struct Suppression {
    line: usize,
    rules: Vec<String>,
    names: Vec<Range<usize>>,
}

fn suppressions(text: &str, index: &LineIndex) -> Vec<Suppression> {
    let mut found = Vec::new();
    for at in memchr::memmem::find_iter(text.as_bytes(), b"rasp-ignore") {
        let line = index.line_of(at) + 1;
        let rest = text.get(at + "rasp-ignore".len()..).unwrap_or("");
        let (next_line, rest) = rest
            .strip_prefix("-next-line")
            .map_or((false, rest), |r| (true, r));
        let tail = rest.lines().next().unwrap_or("");
        let separates = |c: char| c.is_whitespace() || c == ',';
        let mut next = text.len() - rest.len();
        let words: Vec<(usize, &str)> = tail
            .split_inclusive(separates)
            .map(|piece| {
                let start = next;
                next += piece.len();
                (start, piece.trim_end_matches(separates))
            })
            .take_while(|(_, word)| {
                !word.starts_with("--") && !word.starts_with("*/") && !word.starts_with("-->")
            })
            .filter(|(_, word)| {
                !word.is_empty()
                    && word
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '/')
            })
            .collect();
        found.push(Suppression {
            line: if next_line { line + 1 } else { line },
            rules: words.iter().map(|(_, word)| (*word).to_owned()).collect(),
            names: words
                .iter()
                .filter(|(_, word)| word.starts_with("custom/") || rules::meta(word).is_some())
                .map(|(start, word)| *start..start + word.len())
                .collect(),
        });
    }
    found.sort_by_key(|suppression| suppression.line);
    found
}

fn names(suppressions: &[Suppression]) -> Vec<Range<usize>> {
    let mut names: Vec<Range<usize>> = suppressions
        .iter()
        .flat_map(|suppression| suppression.names.iter().cloned())
        .collect();
    names.sort_by_key(|name| name.start);
    names.dedup();
    names
}

fn changes_a_name(names: &[Range<usize>], fix: &Fix) -> bool {
    let next = names.partition_point(|name| name.end <= fix.start);
    names.get(next).is_some_and(|name| name.start < fix.end)
}

fn is_suppressed(suppressions: &[Suppression], line: usize, rule: &str) -> bool {
    let first = suppressions.partition_point(|s| s.line < line);
    suppressions
        .iter()
        .skip(first)
        .take_while(|s| s.line == line)
        .any(|s| s.rules.is_empty() || s.rules.iter().any(|r| r == rule))
}

fn lockfile_conflicts(root: &Path, files: &[PathBuf], plan: &Plan) -> Vec<Diagnostic> {
    const LOCKS: &[(&str, &str)] = &[
        ("package-lock.json", "npm"),
        ("npm-shrinkwrap.json", "npm"),
        ("pnpm-lock.yaml", "pnpm"),
        ("yarn.lock", "yarn"),
        ("bun.lock", "bun"),
        ("bun.lockb", "bun"),
    ];
    let mut by_dir: BTreeMap<String, BTreeMap<&str, &str>> = BTreeMap::new();
    let locks: Vec<&PathBuf> = files
        .par_iter()
        .filter(|path| {
            path.file_name()
                .is_some_and(|name| LOCKS.iter().any(|(lock, _)| name == *lock))
        })
        .collect();
    for path in locks {
        let rel = relative(root, path);
        let (dir, name) = rel.rsplit_once('/').unwrap_or(("", rel.as_str()));
        if let Some((lock, manager)) = LOCKS.iter().find(|(lock, _)| *lock == name) {
            _ = by_dir
                .entry(dir.to_owned())
                .or_default()
                .insert(lock, manager);
        }
    }
    by_dir
        .into_iter()
        .filter_map(|(dir, locks)| {
            let managers: BTreeSet<&str> = locks.values().copied().collect();
            if managers.len() < 2 {
                return None;
            }
            let prefix = if dir.is_empty() {
                String::new()
            } else {
                format!("{dir}/")
            };
            let manifest = format!("{prefix}package.json");
            let path = if root.join(&manifest).is_file() {
                manifest
            } else {
                LOCKS
                    .iter()
                    .find(|(lock, _)| locks.contains_key(lock))
                    .map_or(manifest, |(lock, _)| format!("{prefix}{lock}"))
            };
            let level = plan.level("lockfile-conflict", &path);
            (level != Severity::Off).then(|| Diagnostic {
                rule: "lockfile-conflict".to_owned(),
                severity: level,
                path,
                line: 1,
                column: 1,
                end_line: 1,
                end_column: 1,
                message: format!(
                    "lockfiles from {} package managers: {}",
                    managers.len(),
                    managers.into_iter().collect::<Vec<_>>().join(", ")
                ),
                source: None,
                fixable: false,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{apply_fixes, collect_files};

    #[test]
    fn many_findings_on_one_long_line_take_little_time() {
        let text = "let word = 1; ".repeat(60_000);
        let found = (0..50_000)
            .map(|at| {
                (
                    "typos".to_owned(),
                    crate::diagnostic::Severity::Error,
                    crate::diagnostic::Finding::new(16 * at, 16 * at + 3, String::new()),
                )
            })
            .collect();
        let started = std::time::Instant::now();
        let diagnostics = super::to_diagnostics("a.js", &text, found);
        assert_eq!(diagnostics.len(), 50_000);
        assert!(
            started.elapsed() < std::time::Duration::from_secs(10),
            "{:?}",
            started.elapsed()
        );
    }

    #[test]
    fn ignore_comments_are_found_by_line_in_any_order() {
        let text = "// rasp-ignore-next-line rule-a rasp-ignore rule-b\n\
                    x // rasp-ignore rule-c\n\
                    y // rasp-ignore rule-a // rasp-ignore rule-d\n\
                    z\n\
                    // rasp-ignore-next-line\n\
                    w\n";
        let index = crate::diagnostic::LineIndex::new(text);
        let suppressed = super::suppressions(text, &index);
        let rules = ["rule-a", "rule-b", "rule-c", "rule-d"];
        let silenced: Vec<String> = (0..=7)
            .map(|line| {
                rules
                    .iter()
                    .filter(|rule| super::is_suppressed(&suppressed, line, rule))
                    .map(|rule| rule.trim_start_matches("rule-"))
                    .collect()
            })
            .collect();
        assert_eq!(silenced, ["", "b", "abc", "ad", "", "", "abcd", ""]);
    }

    #[cfg(windows)]
    #[test]
    fn a_tool_path_without_the_verbatim_prefix_is_relative_to_a_verbatim_root() {
        assert_eq!(
            super::relative(
                std::path::Path::new(r"\\?\C:\work\repo"),
                std::path::Path::new("C:/work/repo/src/ok.c")
            ),
            "src/ok.c"
        );
    }
    use crate::config::Config;
    use crate::diagnostic::Fix;

    #[test]
    fn virtualenvs_and_site_packages_are_skipped() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for (path, text) in [
            ("app.py", "x = 1\n"),
            ("myenv/pyvenv.cfg", "home = /usr/bin\n"),
            ("myenv/Lib/site-packages/pkg/mod.py", "y = 2\n"),
            ("myenv/share/data.json", "{}\n"),
            ("vendor-libs/site-packages/other.py", "z = 3\n"),
            ("envs/readme.md", "not a virtualenv\n"),
        ] {
            let file = root.join(path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        }
        let files: Vec<String> = collect_files(root, &[], &Config::default())
            .unwrap()
            .iter()
            .map(|path| super::relative(root, path))
            .collect();
        assert_eq!(files, ["app.py", "envs/readme.md"]);
    }

    #[test]
    fn a_source_folder_with_a_stray_pyvenv_file_is_not_a_virtualenv() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for (path, text) in [
            ("pkg/pyvenv.cfg", "home = /usr/bin\n"),
            ("pkg/core/app.py", "x = 1\n"),
            ("tools/pyvenv.cfg", "home = /usr/bin\n"),
            ("tools/bin/tool.py", "y = 2\n"),
            ("tools/lib/util.py", "y = 2\n"),
            ("posix/pyvenv.cfg", "home = /usr/bin\n"),
            ("posix/bin/python", ""),
            ("posix/lib/tool.py", "y = 2\n"),
            ("windows/pyvenv.cfg", "home = C:/Python\n"),
            ("windows/Scripts/python.exe", ""),
            ("windows/tool.py", "z = 3\n"),
            ("committed/pyvenv.cfg", "home = /usr/bin\n"),
            ("committed/lib/python3.13/site-packages/a.py", "a = 1\n"),
            ("committed/share/data.json", "{}\n"),
        ] {
            let file = root.join(path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        }
        let files: Vec<String> = collect_files(root, &[], &Config::default())
            .unwrap()
            .iter()
            .map(|path| super::relative(root, path))
            .collect();
        assert_eq!(
            files,
            [
                "pkg/core/app.py",
                "pkg/pyvenv.cfg",
                "tools/bin/tool.py",
                "tools/lib/util.py",
                "tools/pyvenv.cfg"
            ]
        );
    }

    #[test]
    fn fixes_apply_back_to_front_and_skip_overlaps() {
        let edits = vec![
            Fix {
                start: 0,
                end: 1,
                replacement: "X".to_owned(),
            },
            Fix {
                start: 2,
                end: 3,
                replacement: String::new(),
            },
            Fix {
                start: 0,
                end: 3,
                replacement: "overlap".to_owned(),
            },
        ];
        assert_eq!(apply_fixes("abc", edits).as_deref(), Some("Xb"), "applied");
    }

    #[test]
    fn a_python_package_named_like_an_output_folder_is_source() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for path in [
            "coverage/__init__.py",
            "coverage/parser.py",
            "tool/build/__init__.py",
            "tool/build/steps/run.py",
            "build/lib/tool/__init__.py",
            "dist/tool.py",
            "node_modules/__init__.py",
        ] {
            let file = root.join(path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, "x = 1\n").unwrap();
        }
        let files: Vec<String> = collect_files(root, &[], &Config::default())
            .unwrap()
            .iter()
            .map(|path| super::relative(root, path))
            .collect();
        assert_eq!(
            files,
            [
                "coverage/__init__.py",
                "coverage/parser.py",
                "tool/build/__init__.py",
                "tool/build/steps/run.py"
            ]
        );
    }
}
