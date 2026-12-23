mod actions;
pub(crate) mod cfamily;
mod checkstyle_compat;
mod checkstyle_config;
pub(crate) mod dart;
mod dart_fix;
mod docker;
pub(crate) mod golang;
pub(crate) mod java;
pub(crate) mod kotlin;
mod kotlin_tokens;
mod links;
mod lint_cache;
pub(crate) mod managed;
mod message;
mod mirror;
pub(crate) mod php;
pub(crate) mod project_formatter;
pub(crate) mod proto;
pub(crate) mod relative;
pub(crate) mod ruby;
pub(crate) mod rust;
pub(crate) mod shell;
#[cfg(feature = "sql")]
mod sql;
pub(crate) mod swift;
pub(crate) mod terraform;
pub(crate) mod tool_key;

pub(crate) use self::cfamily::CppLint;
pub(crate) use self::golang::GoFormat;
pub(crate) use self::java::{JavaFormat, JavaLint};
pub(crate) use self::links::LinksLint;
pub(crate) use self::shell::ShellFormat;
pub(crate) use self::terraform::TerraformLint;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Output};
use std::time::Instant;

use anyhow::{Context as _, Result, bail};
use rayon::prelude::*;
use twox_hash::XxHash3_128;

use crate::config::{Config, FmtConfig};
use crate::diagnostic::{Diagnostic, Fix, LineIndex, Severity};
use crate::engine::{self, Outcome, Plan, ToolFailure};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Formatter {
    Shfmt,
    Gofmt,
    SwiftFormat,
    Ktlint,
    Dart,
    Terraform,
    Rustfmt,
    ClangFormat,
    GoogleJavaFormat,
    Buf,
    Mago,
    Rubocop,
    #[cfg(feature = "sql")]
    Sqruff,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Linter {
    Shellcheck,
    Hadolint,
    Actionlint,
    Govet,
    Swiftlint,
    Ktlint,
    Dart,
    Clippy,
    Buf,
    Mago,
    Rubocop,
    Lychee,
    ClangTidy,
    Java,
    Tflint,
    #[cfg(feature = "sql")]
    Sqruff,
}

impl Linter {
    pub(crate) const fn tool(self) -> &'static str {
        match self {
            Self::Shellcheck => "shellcheck",
            Self::Hadolint => "hadolint",
            Self::Actionlint => "actionlint",
            Self::Govet => "go vet",
            Self::Swiftlint => "swiftlint",
            Self::Ktlint => "ktlint",
            Self::Dart => "dart analyze",
            Self::Clippy => "clippy",
            Self::Buf => "buf lint",
            Self::Mago => "mago",
            Self::Rubocop => "rubocop",
            Self::Lychee => "lychee",
            Self::ClangTidy => "clang-tidy",
            Self::Java => "checkstyle or pmd",
            Self::Tflint => "tflint",
            #[cfg(feature = "sql")]
            Self::Sqruff => "sqruff",
        }
    }
}

pub(crate) type EngineFailure = (Linter, anyhow::Error);

#[derive(Debug)]
pub(crate) struct FileFailure {
    pub(crate) tool: &'static str,
    pub(crate) path: String,
    pub(crate) reason: String,
}

impl std::fmt::Display for FileFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} could not lint {}: {}",
            self.tool, self.path, self.reason
        )
    }
}

impl std::error::Error for FileFailure {}

#[derive(Debug)]
pub(crate) struct FixFailure {
    tool: &'static str,
    reason: String,
}

impl std::fmt::Display for FixFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} could not fix its files: {}", self.tool, self.reason)
    }
}

impl std::error::Error for FixFailure {}

#[derive(Debug)]
struct Crashed(String);

impl std::fmt::Display for Crashed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Crashed {}

#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct Found {
    pub(crate) rule: String,
    pub(crate) severity: Severity,
    pub(crate) path: String,
    pub(crate) line: usize,
    pub(crate) column: usize,
    pub(crate) end_line: usize,
    pub(crate) end_column: usize,
    pub(crate) message: String,
    pub(crate) fixes: Vec<Fix>,
}

pub(crate) fn run_tool(
    tool: &'static managed::Tool,
    args: &[String],
    stdin: Option<&str>,
    cwd: Option<&Path>,
    limits: crate::child::Limits,
) -> Result<Output> {
    run_tool_with(tool, args, &[], stdin, cwd, limits)
}

fn run_tool_with(
    tool: &'static managed::Tool,
    args: &[String],
    settings: &[(&str, &Path)],
    stdin: Option<&str>,
    cwd: Option<&Path>,
    limits: crate::child::Limits,
) -> Result<Output> {
    let binary = tool.binary()?;
    let mut command = Command::new(&binary);
    _ = command
        .args(args)
        .env("CHECKPOINT_DISABLE", "1")
        .env_remove("TF_CLI_ARGS")
        .env_remove("TF_CLI_ARGS_fmt")
        .envs(settings.iter().copied());
    if let Some(dir) = cwd.filter(|dir| !dir.as_os_str().is_empty()) {
        _ = command.current_dir(dir);
    }
    crate::child::output(&mut command, stdin, limits)
        .with_context(|| format!("cannot run {}", binary.display()))
}

pub(crate) struct Corrected {
    pub(crate) path: PathBuf,
    pub(crate) before: Vec<u8>,
    pub(crate) after: Vec<u8>,
}

#[derive(Default)]
pub(crate) struct Fixed {
    files: usize,
    failures: Vec<anyhow::Error>,
    notes: Vec<String>,
}

impl Fixed {
    pub(crate) fn save(&mut self, files: impl IntoIterator<Item = Corrected>) {
        for file in files {
            if file.before == file.after {
                continue;
            }
            match engine::overwrite(&file.path, &file.before, &file.after) {
                Ok(()) => self.files += 1,
                Err(error) => self.fail(engine::Unsaved::new(&file.path, error)),
            }
        }
    }

    pub(crate) fn fail(&mut self, error: impl Into<anyhow::Error>) {
        self.failures.push(error.into());
    }

    pub(crate) fn note(&mut self, note: String) {
        self.notes.push(note);
    }
}

impl From<Result<usize>> for Fixed {
    fn from(result: Result<usize>) -> Self {
        let mut fixed = Self::default();
        match result {
            Ok(files) => fixed.files = files,
            Err(error) => fixed.fail(error),
        }
        fixed
    }
}

pub(crate) fn is_encoded(tool: Formatter, text: &str) -> bool {
    tool == Formatter::Rubocop && ruby::other_encoding(text.as_bytes()).is_some()
}

pub(crate) fn formatter(name: &str) -> Option<Formatter> {
    #[cfg(feature = "sql")]
    if sql::is_sql(name) {
        return Some(Formatter::Sqruff);
    }
    if golang::is_go(name) {
        return Some(Formatter::Gofmt);
    }
    if terraform::is_terraform(name) {
        return Some(Formatter::Terraform);
    }
    if cfamily::is_c_family(name) {
        return Some(Formatter::ClangFormat);
    }
    if java::is_java(name) {
        return Some(Formatter::GoogleJavaFormat);
    }
    if proto::is_proto(name) {
        return Some(Formatter::Buf);
    }
    if php::is_php(name) {
        return Some(Formatter::Mago);
    }
    if ruby::is_ruby(name) && ruby::available() {
        return Some(Formatter::Rubocop);
    }
    if rust::is_rust(name) && rust::can_format() {
        return Some(Formatter::Rustfmt);
    }
    if dart::is_dart(name) && dart::available() {
        return Some(Formatter::Dart);
    }
    if kotlin::is_kotlin(name) && kotlin::available() {
        return Some(Formatter::Ktlint);
    }
    if swift::is_swift(name) && swift::can_format() {
        return Some(Formatter::SwiftFormat);
    }
    shell::is_shell(name).then_some(Formatter::Shfmt)
}

fn not_emptied(text: &str, formatted: String) -> Result<String> {
    if formatted.trim().is_empty() && !text.trim().is_empty() {
        bail!("the formatter printed nothing, so the file was left as it is");
    }
    Ok(formatted)
}

#[cfg(feature = "sql")]
pub(crate) fn is_refused_fix(error: &anyhow::Error) -> bool {
    error.is::<sql::RefusedFix>()
}

#[cfg(not(feature = "sql"))]
pub(crate) const fn is_refused_fix(_: &anyhow::Error) -> bool {
    false
}

#[cfg(feature = "sql")]
pub(crate) fn keeps_code(path: &Path, before: &str, after: &str) -> bool {
    !sql::is_sql(&path.to_string_lossy()) || sql::keeps_code(path, before, after).unwrap_or(false)
}

#[cfg(not(feature = "sql"))]
pub(crate) const fn keeps_code(_: &Path, _: &str, _: &str) -> bool {
    true
}

pub(crate) fn format(
    formatter: Formatter,
    path: &Path,
    text: &str,
    config: &FmtConfig,
) -> Result<String> {
    if formatter == Formatter::Mago && text.is_empty() {
        return Ok(String::new());
    }
    if docker::is_image(path, text) {
        return Ok(text.to_owned());
    }
    let output = match formatter {
        Formatter::Shfmt => shell::format(path, text, &config.shell),
        Formatter::Gofmt => golang::format(path, text, &config.go),
        Formatter::SwiftFormat => swift::format(path, text),
        Formatter::Ktlint => kotlin::format(path, text),
        Formatter::Dart => dart::format(path, text),
        Formatter::Terraform => terraform::format(path, text),
        Formatter::Rustfmt => rust::format(path, text),
        Formatter::ClangFormat => cfamily::format(path, text),
        Formatter::GoogleJavaFormat => java::format(path, text, &config.java),
        Formatter::Buf => proto::format(path, text),
        Formatter::Mago => php::format(path, text),
        Formatter::Rubocop => ruby::format(path, text),
        #[cfg(feature = "sql")]
        Formatter::Sqruff => sql::format(path, text),
    }?;
    not_emptied(text, output)
}

fn format_groups<K: Ord + Copy + Sync>(
    files: &[(&Path, &str)],
    group: impl Fn(&Path) -> Option<K>,
    format: impl Fn(&[(&Path, &str)], K) -> Result<Vec<Result<String>>> + Sync,
) -> Result<Vec<Result<String>>> {
    let mut groups: BTreeMap<K, Vec<usize>> = BTreeMap::new();
    let mut results: Vec<Result<String>> = Vec::with_capacity(files.len());
    for (at, (path, text)) in files.iter().enumerate() {
        if let Some(group) = group(path) {
            groups.entry(group).or_default().push(at);
        }
        results.push(Ok((*text).to_owned()));
    }
    for (group, members) in groups {
        let format = |files: &[(&Path, &str)]| format(files, group);
        let is_large = |at: &usize| {
            files
                .get(*at)
                .is_some_and(|(_, text)| text.len() > LARGE_FILE)
        };
        let (large, small): (Vec<usize>, Vec<usize>) = members.into_iter().partition(is_large);
        let parts: Vec<Vec<usize>> = large
            .into_iter()
            .map(|at| vec![at])
            .chain((!small.is_empty()).then_some(small))
            .collect();
        let cores = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
        let runs = run_bounded(parts, cores, |members| {
            let chosen: Vec<(&Path, &str)> = members
                .iter()
                .filter_map(|at| files.get(*at).copied())
                .collect();
            Ok(members.into_iter().zip(format_halves(&chosen, &format)?))
        });
        for run in runs {
            let run: Result<_> = run.map_err(|_| anyhow::anyhow!("the formatter panicked"))?;
            for (at, result) in run? {
                if let Some(slot) = results.get_mut(at) {
                    *slot = result;
                }
            }
        }
    }
    Ok(results)
}

const LARGE_FILE: usize = 128 * 1024;

fn format_halves(
    files: &[(&Path, &str)],
    format: &impl Fn(&[(&Path, &str)]) -> Result<Vec<Result<String>>>,
) -> Result<Vec<Result<String>>> {
    let stopped = match format(files) {
        Ok(results) => return Ok(results),
        Err(error) => error.downcast::<crate::child::Stopped>()?,
    };
    if files.len() == 1 {
        return Ok(vec![Err(stopped.into())]);
    }
    let mut results = Vec::with_capacity(files.len());
    for half in files.chunks(files.len().div_ceil(2)) {
        results.extend(format_halves(half, format)?);
    }
    Ok(results)
}

pub(crate) const BATCHED: [Formatter; 5] = [
    Formatter::Ktlint,
    Formatter::GoogleJavaFormat,
    Formatter::Rubocop,
    Formatter::Terraform,
    Formatter::Buf,
];

pub(crate) fn format_all(
    formatter: Formatter,
    files: &[(&Path, &str)],
    config: &FmtConfig,
) -> Result<Vec<Result<String>>> {
    let output = match formatter {
        Formatter::Ktlint => kotlin::format_all(files),
        Formatter::GoogleJavaFormat => java::format_all(files, &config.java),
        Formatter::ClangFormat => Ok(cfamily::format_all(files)),
        Formatter::Rubocop => Ok(ruby::format_all(files)),
        Formatter::Terraform => Ok(terraform::format_all(files)),
        Formatter::Buf => Ok(proto::format_all(files)),
        _ => Ok(files
            .iter()
            .map(|(path, text)| format(formatter, path, text, config))
            .collect()),
    }?;
    Ok(files
        .iter()
        .zip(output)
        .map(|((path, text), result)| {
            if docker::is_image(path, text) {
                return Ok((*text).to_owned());
            }
            not_emptied(text, result?)
        })
        .collect())
}

pub(crate) fn linter(path: &Path) -> Option<Linter> {
    if actions::is_workflow(path) {
        return Some(Linter::Actionlint);
    }
    let name = path.file_name()?.to_str()?;
    if docker::may_be_image(name)
        && std::fs::read_to_string(path).is_ok_and(|text| docker::is_image(path, &text))
    {
        return Some(Linter::Hadolint);
    }
    if shell::is_shell(name) {
        return Some(Linter::Shellcheck);
    }
    if golang::is_go(name) || golang::is_go_mod(name) {
        return Some(Linter::Govet);
    }
    if swift::is_swift(name) {
        return Some(Linter::Swiftlint);
    }
    if kotlin::is_kotlin(name) {
        return Some(Linter::Ktlint);
    }
    if dart::is_dart(name) {
        return Some(Linter::Dart);
    }
    if rust::is_rust(name) {
        return Some(Linter::Clippy);
    }
    if proto::is_proto(name) {
        return Some(Linter::Buf);
    }
    if php::is_php(name) {
        return Some(Linter::Mago);
    }
    if ruby::is_ruby(name) {
        return Some(Linter::Rubocop);
    }
    if links::is_markdown(name) {
        return Some(Linter::Lychee);
    }
    if cfamily::is_c_family(name) {
        return Some(Linter::ClangTidy);
    }
    if java::is_java(name) {
        return Some(Linter::Java);
    }
    if terraform::is_terraform(name) {
        return Some(Linter::Tflint);
    }
    #[cfg(feature = "sql")]
    if sql::is_sql(name) {
        return Some(Linter::Sqruff);
    }
    (docker::is_dockerfile(name) && !crate::python::is_python(path)).then_some(Linter::Hadolint)
}

fn named(config: &Config, key: &str) -> bool {
    config.rules.contains_key(key) || config.overrides.iter().any(|o| o.rules.contains_key(key))
}

fn configured(config: &Config, rule: &str) -> bool {
    let family = rule.split_once('/').map_or(rule, |(family, _)| family);
    named(config, rule) || named(config, family)
}

fn reported_rule(config: &Config, rule: String) -> String {
    let Some((family, names)) = rule
        .split_once('/')
        .filter(|(_, names)| names.contains(','))
    else {
        return rule;
    };
    let aliases: Vec<String> = names
        .split(',')
        .map(|name| format!("{family}/{name}"))
        .collect();
    aliases
        .iter()
        .find(|alias| named(config, alias))
        .or_else(|| aliases.first())
        .cloned()
        .unwrap_or(rule)
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct LintOptions {
    pub(crate) fix: bool,
    pub(crate) online: bool,
}

#[cfg(feature = "sql")]
pub(crate) fn in_scope(
    root: &Path,
    files: Vec<PathBuf>,
    formats: bool,
    stdin: Option<&str>,
) -> Result<Vec<PathBuf>> {
    if files
        .iter()
        .any(|file| linter(file) == Some(Linter::Sqruff))
    {
        sql::in_scope(root, files, formats, stdin)
    } else {
        Ok(files)
    }
}

#[cfg(not(feature = "sql"))]
#[expect(
    clippy::unnecessary_wraps,
    reason = "the signature is the one of the build with SQL"
)]
pub(crate) fn in_scope(
    _: &Path,
    files: Vec<PathBuf>,
    _: bool,
    _: Option<&str>,
) -> Result<Vec<PathBuf>> {
    Ok(files)
}

fn collect(
    root: &Path,
    config: &Config,
    files: &[PathBuf],
    options: LintOptions,
    jobs: usize,
    failures: &mut Vec<(Linter, anyhow::Error)>,
) -> Vec<Found> {
    let mut by_linter: BTreeMap<Linter, Vec<PathBuf>> = BTreeMap::new();
    for file in files {
        if let Some(linter) = linter(file) {
            by_linter.entry(linter).or_default().push(file.clone());
        }
    }
    let mut found = Vec::new();
    let mut prepared = BTreeMap::new();
    let mut work = Vec::new();
    for (linter, files) in by_linter {
        let online = linter == Linter::Lychee && (options.online || config.lint.links.online());
        let mut ready = if options.fix || online {
            lint_cache::Prepared::uncached(files)
        } else {
            lint_cache::prepare(root, linter, files, &lint_settings(linter, config))
        };
        found.append(&mut ready.hits);
        let misses = std::mem::take(&mut ready.misses);
        if !misses.is_empty() {
            work.push((linter, misses, ready.caching()));
        }
        drop(prepared.insert(linter, ready));
    }
    let engines: Vec<Linter> = work.iter().map(|(linter, _, _)| *linter).collect();
    let results = run_bounded(work, jobs, |(linter, files, track)| {
        run_linter(linter, root, config, &files, options, track)
    });
    for (linter, result) in engines.into_iter().zip(results) {
        match result {
            Ok(Ok(linted)) => {
                if let Some(ready) = prepared.remove(&linter) {
                    ready.finish(&linted);
                }
                found.extend(linted.found);
                failures.extend(
                    linted
                        .failed
                        .into_iter()
                        .map(|failure| (linter, anyhow::Error::new(failure))),
                );
            }
            Ok(Err(error)) => failures.push((linter, error)),
            Err(panic) => failures.push((
                linter,
                anyhow::anyhow!(
                    "{} panicked: {}",
                    linter.tool(),
                    panic_message(panic.as_ref())
                ),
            )),
        }
    }
    found
}

pub(crate) fn take_notes() -> impl Iterator<Item = String> {
    rust::take_notes()
        .into_iter()
        .chain(swift::take_notes())
        .chain(project_formatter::take_notes())
}

fn reason(output: &Output) -> String {
    let stderr = message::message(&String::from_utf8_lossy(&output.stderr));
    if !stderr.is_empty() {
        return stderr;
    }
    #[cfg(unix)]
    if let Some(signal) = std::os::unix::process::ExitStatusExt::signal(&output.status) {
        return format!("killed by signal {signal}");
    }
    output.status.code().map_or_else(
        || "exited without a status".to_owned(),
        |code| format!("exited with code {code} and printed no error"),
    )
}

fn reason_from(output: &Output, marker: &str) -> String {
    let stderr = String::from_utf8_lossy(&output.stderr);
    let lines: Vec<&str> = stderr
        .lines()
        .skip_while(|line| !line.contains(marker))
        .collect();
    if lines.is_empty() {
        reason(output)
    } else {
        message::message(&lines.join("\n"))
    }
}

fn panic_message(panic: &(dyn std::any::Any + Send)) -> &str {
    panic
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| panic.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("no message")
}

fn lint_jobs(value: Option<&str>, cores: usize) -> (usize, Option<String>) {
    let default = cores.div_euclid(4).clamp(1, 4);
    let Some(value) = value.map(str::trim).filter(|value| !value.is_empty()) else {
        return (default, None);
    };
    match value.parse::<usize>() {
        Ok(jobs) if jobs > 0 => (jobs, None),
        _ => (
            default,
            Some(format!(
                "RASP_LINT_JOBS must be a whole number above 0, not `{value}`, so {default} lint engines run at once"
            )),
        ),
    }
}

fn run_bounded<T, R, F>(items: Vec<T>, jobs: usize, work: F) -> Vec<std::thread::Result<R>>
where
    T: Send,
    R: Send,
    F: Fn(T) -> R + Sync,
{
    let workers = jobs.clamp(1, items.len().max(1));
    let queue = std::sync::Mutex::new(items.into_iter().enumerate());
    let done = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..workers {
            drop(scope.spawn(|| {
                loop {
                    let next = queue
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .next();
                    let Some((index, item)) = next else {
                        break;
                    };
                    let result =
                        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(item)));
                    done.lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .push((index, result));
                }
            }));
        }
    });
    let mut done = done
        .into_inner()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    done.sort_unstable_by_key(|(index, _)| *index);
    done.into_iter().map(|(_, result)| result).collect()
}

fn lint_batches(
    tool: &'static str,
    root: &Path,
    files: &[PathBuf],
    check: impl Fn(&[String]) -> Result<Vec<Found>> + Sync,
) -> Result<lint_cache::Linted> {
    let failure = |rel: &String, error: anyhow::Error| -> Result<FileFailure> {
        let reason = match error.downcast::<Crashed>() {
            Ok(crashed) => crashed.0,
            Err(error) => error.downcast::<crate::child::Stopped>()?.to_string(),
        };
        Ok(FileFailure {
            tool,
            path: rel.clone(),
            reason,
        })
    };
    let cores = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
    let mut linted = lint_cache::Linted::from(Vec::new());
    for chunk in files.chunks(256) {
        let rels: Vec<String> = chunk
            .iter()
            .map(|file| engine::relative(root, file))
            .collect();
        let error = match check(&rels) {
            Ok(found) => {
                linted.found.extend(found);
                continue;
            }
            Err(error) => error,
        };
        if let [rel] = rels.as_slice() {
            linted.failed.push(failure(rel, error)?);
            continue;
        }
        if !error.is::<Crashed>() && !error.is::<crate::child::Stopped>() {
            return Err(error);
        }
        let alone = run_bounded(rels.iter().collect(), cores.div_ceil(2), |rel| {
            check(std::slice::from_ref(rel))
        });
        for (rel, result) in rels.iter().zip(alone) {
            match result.map_err(|_| anyhow::anyhow!("{tool} panicked"))? {
                Ok(found) => linted.found.extend(found),
                Err(error) => linted.failed.push(failure(rel, error)?),
            }
        }
    }
    Ok(linted)
}

fn lint_settings(linter: Linter, config: &Config) -> String {
    match linter {
        Linter::Lychee => format!("{:?}", config.lint.links),
        _ => String::new(),
    }
}

fn run_linter(
    linter: Linter,
    root: &Path,
    config: &Config,
    files: &[PathBuf],
    options: LintOptions,
    track: bool,
) -> Result<lint_cache::Linted> {
    if linter == Linter::Lychee {
        return links::lint(root, files, &config.lint.links, options.online, track);
    }
    let found = match linter {
        Linter::Shellcheck => return shell::lint(root, files),
        Linter::Hadolint => return docker::lint(root, files),
        Linter::Actionlint => return actions::lint(root, files),
        Linter::Govet => return golang::lint(root, files, options.online),
        Linter::Tflint => return terraform::lint(root, files, &config.lint.terraform),
        Linter::Swiftlint => return swift::lint(root, files),
        Linter::Ktlint => kotlin::lint(root, files),
        Linter::Dart => dart::lint(root, files),
        Linter::Clippy => rust::lint(root, files, options.online),
        Linter::Buf => return proto::lint(root, files),
        Linter::Mago => php::lint(root, files),
        Linter::Rubocop => ruby::lint(root, files),
        Linter::Lychee => Ok(Vec::new()),
        Linter::ClangTidy => {
            return cfamily::lint(root, files, &config.lint.cpp, !options.fix);
        }
        Linter::Java => return java::lint(root, files, &config.lint.java),
        #[cfg(feature = "sql")]
        Linter::Sqruff => return sql::lint(root, files),
    }?;
    Ok(found.into())
}

type Fixer<'a> = &'a dyn Fn(&Path, &[PathBuf]) -> Fixed;

struct Requirement {
    name: &'static str,
    install: &'static str,
    fallback: Option<&'static str>,
    available: fn() -> bool,
}

impl Requirement {
    fn is_met(&self) -> bool {
        self.fallback.is_some() || (self.available)()
    }
}

const JAVA: Requirement = Requirement {
    name: "Java",
    install: "install a JDK or set JAVA_HOME or RASP_JAVA",
    fallback: None,
    available: kotlin::available,
};

const DART: Requirement = Requirement {
    name: "the Dart SDK",
    install: "install it or set RASP_DART",
    fallback: None,
    available: dart::available,
};

const RUBOCOP: Requirement = Requirement {
    name: "RuboCop",
    install: "run `gem install rubocop`",
    fallback: None,
    available: ruby::available,
};

const GO: Requirement = Requirement {
    name: "Go",
    install: "install Go or set RASP_GO",
    fallback: Some("were only checked for what vet finds without types"),
    available: golang::available,
};

const CARGO: Requirement = Requirement {
    name: "cargo",
    install: "install Rust with rustup or set RASP_CARGO",
    fallback: None,
    available: rust::available,
};

const fn requirement(linter: Linter) -> Option<(&'static Requirement, &'static str)> {
    match linter {
        Linter::Ktlint => Some((&JAVA, "Kotlin")),
        Linter::Java => Some((&JAVA, "Java")),
        Linter::Dart => Some((&DART, "Dart")),
        Linter::Rubocop => Some((&RUBOCOP, "Ruby")),
        Linter::Govet => Some((&GO, "Go")),
        Linter::Clippy => Some((&CARGO, "Rust")),
        _ => None,
    }
}

fn missing_runtimes(files: &[PathBuf]) -> Vec<String> {
    let mut skipped: BTreeMap<&'static str, (&'static Requirement, BTreeSet<&'static str>)> =
        BTreeMap::new();
    for engine in files.iter().filter_map(|file| linter(file)) {
        if let Some((needed, language)) = requirement(engine)
            && !(needed.available)()
        {
            skipped
                .entry(needed.name)
                .or_insert_with(|| (needed, BTreeSet::new()))
                .1
                .extend([language]);
        }
    }
    skipped
        .into_iter()
        .map(|(name, (needed, languages))| {
            let languages: Vec<&str> = languages.into_iter().collect();
            format!(
                "{name} is not installed, so {} files {}; {}",
                languages.join(" and "),
                needed.fallback.unwrap_or("were not linted"),
                needed.install
            )
        })
        .collect()
}

fn digests(files: &[PathBuf]) -> HashMap<PathBuf, u128> {
    files
        .par_iter()
        .filter(|file| linter(file).is_some())
        .filter_map(|file| {
            let bytes = std::fs::read(file).ok()?;
            Some((file.clone(), XxHash3_128::oneshot(&bytes)))
        })
        .collect()
}

fn write_fixes(
    root: &Path,
    found: &mut [Found],
    before: &HashMap<PathBuf, u128>,
    outcome: &mut Outcome,
    unfixed: &mut Vec<EngineFailure>,
) {
    let mut edits: BTreeMap<String, Vec<Fix>> = BTreeMap::new();
    for item in found {
        edits
            .entry(item.path.clone())
            .or_default()
            .append(&mut item.fixes);
    }
    for (path, fixes) in edits.into_iter().filter(|(_, f)| !f.is_empty()) {
        let absolute = root.join(&path);
        let Ok(text) = std::fs::read_to_string(&absolute) else {
            continue;
        };
        let now = XxHash3_128::oneshot(text.as_bytes());
        if before.get(&absolute).is_some_and(|digest| *digest != now) {
            continue;
        }
        let count = fixes.len();
        if let Some(updated) = engine::apply_fixes(&text, fixes)
            && updated != text
        {
            match engine::overwrite(&absolute, &text, updated) {
                Ok(()) => {
                    outcome.files_fixed += 1;
                    outcome.fixes_applied += count;
                }
                Err(error) => unfixed.extend(
                    linter(&absolute)
                        .map(|tool| (tool, engine::Unsaved::new(&absolute, error).into())),
                ),
            }
        }
    }
}

fn run_fixers(
    root: &Path,
    files: &[PathBuf],
    online: bool,
    unfixed: &mut Vec<EngineFailure>,
) -> (usize, Vec<String>) {
    let sources = |fixer: Linter| -> Vec<PathBuf> {
        files
            .iter()
            .filter(|file| linter(file) == Some(fixer))
            .cloned()
            .collect()
    };
    let fixers: &[(Linter, Fixer<'_>)] = &[
        #[cfg(feature = "sql")]
        (Linter::Sqruff, &sql::fix),
        (Linter::Clippy, &|root, files| {
            rust::fix(root, files, online).into()
        }),
        (Linter::Swiftlint, &|root, files| {
            swift::fix(root, files).into()
        }),
        (Linter::Ktlint, &kotlin::fix),
        (Linter::Dart, &dart_fix::fix),
        (Linter::Mago, &php::fix),
        (Linter::Rubocop, &ruby::fix),
    ];
    let mut fixed = 0;
    let mut notes = Vec::new();
    for &(fixer, run) in fixers {
        let sources = sources(fixer);
        if sources.is_empty() {
            continue;
        }
        let result = run(root, &sources);
        fixed += result.files;
        notes.extend(result.notes);
        unfixed.extend(result.failures.into_iter().map(|error| (fixer, error)));
    }
    (fixed, notes)
}

pub(crate) fn lint(
    root: &Path,
    config: &Config,
    files: &[PathBuf],
    options: LintOptions,
) -> Result<(Outcome, Vec<EngineFailure>, Vec<String>)> {
    let fix = options.fix;
    let started = Instant::now();
    let files = &in_scope(root, files.to_vec(), false, None)?;
    let plan = Plan::new(config, &[])?;
    let mut outcome = Outcome::default();
    let mut unfixed = Vec::new();
    let mut warnings = Vec::new();
    if fix {
        (outcome.files_fixed, warnings) = run_fixers(root, files, options.online, &mut unfixed);
    }
    let (jobs, jobs_warning) = lint_jobs(
        std::env::var("RASP_LINT_JOBS").ok().as_deref(),
        std::thread::available_parallelism().map_or(1, std::num::NonZero::get),
    );
    let mut failures = Vec::new();
    let before = if fix { digests(files) } else { HashMap::new() };
    let mut found = collect(root, config, files, options, jobs, &mut failures);
    if fix {
        write_fixes(root, &mut found, &before, &mut outcome, &mut unfixed);
        if outcome.files_fixed > 0 {
            failures.clear();
            found = collect(root, config, files, options, jobs, &mut failures);
        }
    }
    let broken: Vec<Linter> = failures.iter().map(|(linter, _)| *linter).collect();
    for (linter, error) in unfixed {
        if error.is::<engine::Unsaved>() || is_refused_fix(&error) {
            failures.push((linter, error));
            continue;
        }
        if broken.contains(&linter) {
            continue;
        }
        let error = if error.is::<managed::NotInstalled>() {
            error
        } else {
            anyhow::Error::new(FixFailure {
                tool: linter.tool(),
                reason: format!("{error:#}"),
            })
        };
        failures.push((linter, error));
    }
    let mut texts: BTreeMap<String, (String, LineIndex)> = BTreeMap::new();
    for mut item in found {
        item.rule = reported_rule(config, item.rule);
        let severity = if configured(config, &item.rule) {
            plan.engine_level(&item.rule, &item.path)
        } else {
            item.severity
        };
        if severity == Severity::Off {
            continue;
        }
        let (text, index) = texts.entry(item.path.clone()).or_insert_with(|| {
            let text = std::fs::read_to_string(root.join(&item.path)).unwrap_or_default();
            let index = LineIndex::new(&text);
            (text, index)
        });
        outcome.diagnostics.push(Diagnostic {
            source: Some(crate::rules::mask_secrets(index.line_text(text, item.line)).into_owned()),
            rule: item.rule,
            severity,
            path: item.path,
            line: item.line,
            column: item.column,
            end_line: item.end_line,
            end_column: item.end_column,
            message: item.message,
            fixable: !item.fixes.is_empty(),
        });
    }
    outcome.diagnostics.sort();
    outcome.files_checked = files
        .iter()
        .filter_map(|file| linter(file))
        .filter(|engine| requirement(*engine).is_none_or(|(needed, _)| needed.is_met()))
        .count();
    outcome.duration = started.elapsed();
    outcome.failed = failures
        .iter()
        .map(|(linter, error)| ToolFailure::new(linter.tool(), error))
        .collect();
    warnings.extend(missing_runtimes(files));
    warnings.extend(cfamily::missing_headers(root, config, &outcome.diagnostics));
    warnings.extend(jobs_warning);
    Ok((outcome, failures, warnings))
}

#[derive(Debug, Clone, Copy)]
struct Ecosystem {
    name: &'static str,
    tools: &'static [&'static managed::Tool],
}

const ECOSYSTEMS: &[Ecosystem] = &[
    Ecosystem {
        name: "shell",
        tools: &[&shell::SHFMT, &shell::SHELLCHECK],
    },
    Ecosystem {
        name: "dockerfile",
        tools: &[&docker::HADOLINT],
    },
    Ecosystem {
        name: "swift",
        tools: &[&swift::SWIFTLINT],
    },
    Ecosystem {
        name: "kotlin",
        tools: &[&kotlin::KTLINT],
    },
    Ecosystem {
        name: "terraform",
        tools: &[&terraform::TERRAFORM, &terraform::TFLINT],
    },
    Ecosystem {
        name: "c-family",
        tools: &[&cfamily::CLANG_FORMAT, &cfamily::CLANG_TIDY],
    },
    Ecosystem {
        name: "java",
        tools: &[&java::GOOGLE_JAVA_FORMAT, &java::CHECKSTYLE],
    },
    Ecosystem {
        name: "protobuf",
        tools: &[&proto::BUF],
    },
    Ecosystem {
        name: "php",
        tools: &[&php::MAGO],
    },
    Ecosystem {
        name: "markdown",
        tools: &[&links::LYCHEE],
    },
    Ecosystem {
        name: "github-actions",
        tools: &[&actions::ACTIONLINT, &shell::SHELLCHECK],
    },
];

fn ecosystem(path: &Path) -> Option<&'static str> {
    linter(path).map(|linter| match linter {
        Linter::Shellcheck => "shell",
        Linter::Hadolint => "dockerfile",
        Linter::Actionlint => "github-actions",
        Linter::Govet => "go",
        Linter::Swiftlint => "swift",
        Linter::Ktlint => "kotlin",
        Linter::Dart => "dart",
        Linter::Clippy => "rust",
        Linter::Buf => "protobuf",
        Linter::Mago => "php",
        Linter::Rubocop => "ruby",
        Linter::Lychee => "markdown",
        Linter::ClangTidy => "c-family",
        Linter::Java => "java",
        Linter::Tflint => "terraform",
        #[cfg(feature = "sql")]
        Linter::Sqruff => "sql",
    })
}

const TOOLCHAINS: &[(&str, &str)] = &[
    (
        "go",
        "gofmt built into rasp, go vet and go mod tidy from your Go toolchain",
    ),
    ("swift", "swift-format from your Swift toolchain"),
    ("kotlin", "your Java to run ktlint"),
    ("dart", "dart format and dart analyze from your Dart SDK"),
    ("rust", "rustfmt and cargo clippy from your Rust toolchain"),
    ("ruby", "your RuboCop"),
    ("java", "your Java to run Checkstyle or PMD"),
    ("sql", "sqruff, compiled into rasp"),
];

pub(crate) fn walk(roots: &[PathBuf]) -> impl Iterator<Item = PathBuf> {
    paths(roots, |builder| {
        _ = builder
            .hidden(false)
            .filter_entry(|entry| entry.file_name() != ".git");
    })
}

pub(crate) fn walk_lintable(roots: &[PathBuf], vendored: bool) -> impl Iterator<Item = PathBuf> {
    let workflows = paths(roots, |builder| {
        _ = builder
            .hidden(false)
            .git_ignore(false)
            .max_depth(Some(3))
            .filter_entry(|entry| match entry.depth() {
                1 => entry.file_name() == ".github",
                2 => entry.file_name() == "workflows",
                _ => true,
            });
    })
    .filter(|path| actions::is_workflow(path));
    paths(roots, move |builder| {
        _ = builder.hidden(false).filter_entry(move |entry| {
            entry.file_name() != ".git"
                && (vendored
                    || entry.depth() == 0
                    || !entry.file_type().is_some_and(|kind| kind.is_dir())
                    || !engine::is_vendored(entry.path()))
        });
    })
    .chain(workflows)
}

pub(crate) fn paths(
    roots: &[PathBuf],
    configure: impl FnOnce(&mut ignore::WalkBuilder),
) -> impl Iterator<Item = PathBuf> {
    let (files, dirs): (Vec<PathBuf>, Vec<PathBuf>) =
        roots.iter().cloned().partition(|root| root.is_file());
    let walked = dirs.split_first().map(|(first, rest)| {
        let mut builder = ignore::WalkBuilder::new(first);
        for dir in rest {
            _ = builder.add(dir);
        }
        configure(&mut builder);
        builder.build()
    });
    files.into_iter().chain(
        walked
            .into_iter()
            .flatten()
            .filter_map(|entry| {
                entry
                    .map_err(|error| crate::skipped::walk_error(&error))
                    .ok()
            })
            .map(ignore::DirEntry::into_path),
    )
}

pub(crate) fn detect(root: &Path) -> Vec<&'static str> {
    let mut found = Vec::new();
    for path in walk(&[root.to_path_buf()]) {
        if let Some(name) = ecosystem(&path)
            && !found.contains(&name)
        {
            found.push(name);
        }
    }
    found
}

fn suggest_audit(root: &Path, out: &mut impl std::io::Write) -> Result<()> {
    if let Ok(web) = crate::config::load(root, None).map(|loaded| loaded.config.audit.web)
        && web.dir.is_none()
        && web.urls.is_empty()
        && web.urls_from.is_empty()
        && let Some(text) = crate::audit::suggest::suggestion(root)
    {
        write!(out, "{text}")?;
    }
    Ok(())
}

pub(crate) fn init(root: &Path) -> Result<ExitCode> {
    let found = detect(root);
    let mut out = std::io::stdout().lock();
    if found.is_empty() {
        writeln!(
            out,
            "no ecosystem here needs an external tool; run `rasp init --agents` to wire coding agents or `rasp init --ci github` to add a CI workflow"
        )?;
        suggest_audit(root, &mut out)?;
        crate::footer::say("Looked for ecosystems");
        return Ok(ExitCode::SUCCESS);
    }
    crate::footer::say(format!(
        "Set up {}",
        crate::style::plural(found.len(), "ecosystem")
    ));
    for (name, uses) in TOOLCHAINS.iter().filter(|(name, _)| found.contains(name)) {
        writeln!(out, "{name}: uses {uses}")?;
    }
    for eco in ECOSYSTEMS.iter().filter(|eco| found.contains(&eco.name)) {
        for tool in eco.tools.iter().filter(|tool| tool.native()) {
            let path = tool.binary()?;
            writeln!(
                out,
                "{}: {} {} at {}",
                eco.name,
                tool.name,
                tool.version,
                path.display()
            )?;
        }
    }
    suggest_audit(root, &mut out)?;
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    #[test]
    fn bounded_runs_keep_order_cap_concurrency_and_keep_going_after_a_panic() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let active = AtomicUsize::new(0);
        let peak = AtomicUsize::new(0);
        let finished = AtomicUsize::new(0);
        let results = super::run_bounded((0..6).collect(), 2, |n: u32| {
            let now = active.fetch_add(1, Ordering::SeqCst) + 1;
            _ = peak.fetch_max(now, Ordering::SeqCst);
            std::thread::sleep(std::time::Duration::from_millis(30));
            _ = active.fetch_sub(1, Ordering::SeqCst);
            _ = finished.fetch_add(1, Ordering::SeqCst);
            assert_ne!(n, 2, "engine two panics");
            if n == 4 { Err(n) } else { Ok(n) }
        });
        assert_eq!(finished.load(Ordering::SeqCst), 6, "every engine ran");
        assert_eq!(
            peak.load(Ordering::SeqCst),
            2,
            "never more than two at once"
        );
        let outcomes: Vec<Option<Result<u32, u32>>> =
            results.iter().map(|r| r.as_ref().ok().copied()).collect();
        assert_eq!(
            outcomes,
            [
                Some(Ok(0)),
                Some(Ok(1)),
                None,
                Some(Ok(3)),
                Some(Err(4)),
                Some(Ok(5))
            ],
            "results in input order, the panic in its own slot"
        );
        let panic = results.into_iter().nth(2).unwrap().unwrap_err();
        assert_eq!(
            super::panic_message(panic.as_ref()),
            "assertion `left != right` failed: engine two panics\n  left: 2\n right: 2"
        );
    }

    #[test]
    fn lint_jobs_default_override_and_warn_on_bad_values() {
        assert_eq!(super::lint_jobs(None, 8), (2, None));
        assert_eq!(super::lint_jobs(Some(""), 2), (1, None));
        assert_eq!(super::lint_jobs(Some("32"), 64), (32, None));
        assert_eq!(super::lint_jobs(None, 64), (4, None));
        for bad in ["0", "abc", "-1"] {
            let (jobs, warning) = super::lint_jobs(Some(bad), 8);
            assert_eq!(jobs, 2, "{bad}");
            assert_eq!(
                warning.as_deref(),
                Some(
                    format!(
                        "RASP_LINT_JOBS must be a whole number above 0, not `{bad}`, so 2 lint engines run at once"
                    )
                    .as_str()
                ),
                "{bad}"
            );
        }
    }

    use super::detect;

    #[test]
    fn detects_every_ecosystem() {
        let dir = tempfile::tempdir().unwrap();
        let files = [
            ("deploy.sh", "shell"),
            ("Dockerfile", "dockerfile"),
            (".github/workflows/ci.yml", "github-actions"),
            ("main.go", "go"),
            ("App.swift", "swift"),
            ("App.kt", "kotlin"),
            ("lib/main.dart", "dart"),
            ("src/lib.rs", "rust"),
            ("api.proto", "protobuf"),
            ("index.php", "php"),
            ("Gemfile", "ruby"),
            ("README.md", "markdown"),
            ("main.tf", "terraform"),
            ("src/vec.cpp", "c-family"),
            ("App.java", "java"),
        ];
        for (rel, _) in files {
            let path = dir.path().join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "").unwrap();
        }
        let found = detect(dir.path());
        for (rel, ecosystem) in files {
            assert!(
                found.contains(&ecosystem),
                "{rel} is {ecosystem}: {found:?}"
            );
        }
    }
}
