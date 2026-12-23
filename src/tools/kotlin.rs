use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::OnceLock;

use anyhow::{Context as _, Result, bail};
use serde::Deserialize;

use super::kotlin_tokens::{accessor_semicolons, empty_else_branches};
use super::managed::{Archive, Asset, Tool};
use super::mirror::Mirror;
use super::{Corrected, Fixed, Found};
use crate::diagnostic::Severity;

const KTLINT_URL: &str = "https://github.com/pinterest/ktlint/releases/download/2.0.0/ktlint";
const KTLINT_SHA256: &str = "863fb449dff3d682a28eef9d00efec86e7da80228a413a11d235eda7472478e5";

pub(crate) static KTLINT: Tool = Tool {
    name: "ktlint",
    version: "2.0.0",
    env: "RASP_KTLINT",
    assets: &[
        Asset {
            target: "linux-x86_64",
            url: KTLINT_URL,
            sha256: KTLINT_SHA256,
            archive: Archive::Raw,
            member: "",
        },
        Asset {
            target: "linux-aarch64",
            url: KTLINT_URL,
            sha256: KTLINT_SHA256,
            archive: Archive::Raw,
            member: "",
        },
        Asset {
            target: "macos-x86_64",
            url: KTLINT_URL,
            sha256: KTLINT_SHA256,
            archive: Archive::Raw,
            member: "",
        },
        Asset {
            target: "macos-aarch64",
            url: KTLINT_URL,
            sha256: KTLINT_SHA256,
            archive: Archive::Raw,
            member: "",
        },
        Asset {
            target: "windows-x86_64",
            url: KTLINT_URL,
            sha256: KTLINT_SHA256,
            archive: Archive::Raw,
            member: "",
        },
    ],
};

pub(crate) fn is_kotlin(name: &str) -> bool {
    name.rsplit_once('.')
        .is_some_and(|(_, ext)| ext == "kt" || ext == "kts")
}

pub(crate) fn java() -> Option<&'static PathBuf> {
    static FOUND: OnceLock<Option<PathBuf>> = OnceLock::new();
    FOUND
        .get_or_init(|| {
            let name = if cfg!(windows) { "java.exe" } else { "java" };
            let explicit = std::env::var_os("RASP_JAVA").map(PathBuf::from);
            let home = std::env::var_os("JAVA_HOME")
                .map(|home| PathBuf::from(home).join("bin").join(name));
            let on_path: Vec<PathBuf> = std::env::var_os("PATH").map_or_default(|path| {
                std::env::split_paths(&path)
                    .map(|dir| dir.join(name))
                    .collect()
            });
            let installed = home
                .into_iter()
                .chain(on_path)
                .filter(|path| path.is_file());
            explicit
                .into_iter()
                .chain(installed)
                .find(|path| runs(path))
        })
        .as_ref()
}

fn runs(java: &Path) -> bool {
    Command::new(java)
        .arg("-version")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

pub(crate) fn available() -> bool {
    java().is_some()
}

const JVM_LOGS_TO_STDERR: [&str; 2] = ["-Xlog:disable", "-Xlog:all=warning:stderr"];

pub(crate) fn jvm(java: &Path) -> Command {
    let mut command = Command::new(java);
    _ = command.args(JVM_LOGS_TO_STDERR);
    if cfg!(target_os = "linux") && !utf8_locale() {
        _ = command.env("LC_ALL", "C.UTF-8");
    }
    command
}

fn utf8_locale() -> bool {
    ["LC_ALL", "LC_CTYPE", "LANG"]
        .iter()
        .filter_map(std::env::var_os)
        .find(|value| !value.is_empty())
        .is_some_and(|value| {
            let name = value.to_string_lossy().to_ascii_lowercase();
            name.contains("utf-8") || name.contains("utf8")
        })
}

fn ktlint(
    args: &[String],
    stdin: Option<&str>,
    dir: &Path,
    limits: crate::child::Limits,
) -> Result<Output> {
    let java = java().context("ktlint needs Java; install a JDK or set JAVA_HOME or RASP_JAVA")?;
    let jar = KTLINT.binary()?;
    let mut command = jvm(java);
    _ = command.arg("-jar").arg(&jar).args(args).current_dir(dir);
    crate::child::output(&mut command, stdin, limits)
        .with_context(|| format!("cannot run {}", java.display()))
}

fn failure(output: &Output) -> String {
    let text = String::from_utf8_lossy(&output.stderr)
        .lines()
        .filter(|line| !line.contains(" INFO ") && !line.contains(" WARN "))
        .collect::<Vec<_>>()
        .join("\n");
    if text.trim().is_empty() {
        super::reason(output)
    } else {
        super::message::message(&text)
    }
}

pub(crate) fn format(path: &Path, text: &str) -> Result<String> {
    if !super::project_formatter::formats_kotlin(path) {
        return Ok(text.to_owned());
    }
    if COMMENT_BEFORE_HANDLER.is_match(text) {
        return format_alone(path, text);
    }
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    let args = [
        "--stdin".to_owned(),
        "--format".to_owned(),
        format!("--stdin-path={}", path.display()),
        "--log-level=error".to_owned(),
    ];
    let output = ktlint(&args, Some(text), dir, crate::child::Limits::per_file(1))?;
    if output.stdout.is_empty() && !output.status.success() {
        bail!("ktlint failed on {}: {}", path.display(), failure(&output));
    }
    let formatted = without_split_semicolons(path, text, &String::from_utf8(output.stdout)?)?;
    if keeps_bars(text, &formatted) {
        return Ok(formatted);
    }
    format_alone(path, text)
}

fn format_alone(path: &Path, text: &str) -> Result<String> {
    format_all(&[(path, text)])?
        .pop()
        .context("ktlint formatted no file")?
}

fn keeps_bars(before: &str, after: &str) -> bool {
    before.matches('|').count() == after.matches('|').count()
}

fn without_split_semicolons(path: &Path, before: &str, after: &str) -> Result<String> {
    if !before.contains(';') {
        return Ok(after.to_owned());
    }
    if empty_else_branches(before) != empty_else_branches(after) {
        bail!(
            "ktlint would remove the `;` that ends an empty `else` in {}",
            path.display()
        );
    }
    let written = accessor_semicolons(before);
    if written.iter().all(|semicolon| semicolon.split) {
        return Ok(after.to_owned());
    }
    if written.iter().any(|semicolon| semicolon.split) {
        bail!("ktlint would break an accessor in {}", path.display());
    }
    let mut kept = String::with_capacity(after.len());
    let mut copied = 0;
    for semicolon in accessor_semicolons(after) {
        if semicolon.split {
            let code = after.get(copied..semicolon.start).unwrap_or_default();
            kept.push_str(code.trim_end_matches([' ', '\t']));
            copied = semicolon.start + 1;
        }
    }
    kept.push_str(after.get(copied..).unwrap_or_default());
    Ok(kept)
}

pub(crate) fn format_all(files: &[(&Path, &str)]) -> Result<Vec<Result<String>>> {
    super::format_groups(
        files,
        |path| super::project_formatter::formats_kotlin(path).then_some(()),
        |files, ()| format_all_with_ktlint(files),
    )
}

static COMMENT_BEFORE_HANDLER: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    #[expect(clippy::expect_used, reason = "the pattern is a constant")]
    regex::Regex::new(r"(?://[^\n]*\n|\*/)\s*(?:catch|finally)\b").expect("the pattern compiles")
});

const WHEN_BRACES: &str = "when-entry-bracing";

const TRY_SPACING: &str = "try-catch-finally-spacing";

fn format_all_with_ktlint(files: &[(&Path, &str)]) -> Result<Vec<Result<String>>> {
    let (commented, plain): (Vec<_>, Vec<_>) = files
        .iter()
        .copied()
        .enumerate()
        .partition(|(_, (_, text))| COMMENT_BEFORE_HANDLER.is_match(text));
    let mut results = Vec::with_capacity(files.len());
    for (members, disabled) in [(plain, &[][..]), (commented, &[TRY_SPACING][..])] {
        if members.is_empty() {
            continue;
        }
        let (places, sources): (Vec<usize>, Vec<(&Path, &str)>) = members.into_iter().unzip();
        results.extend(
            places
                .into_iter()
                .zip(format_keeping_bars(&sources, disabled)?),
        );
    }
    results.sort_unstable_by_key(|(place, _)| *place);
    Ok(results.into_iter().map(|(_, result)| result).collect())
}

fn format_keeping_bars(files: &[(&Path, &str)], disabled: &[&str]) -> Result<Vec<Result<String>>> {
    let mut results = format_mirrored(files, disabled)?;
    let damaged: Vec<usize> = files
        .iter()
        .zip(&results)
        .enumerate()
        .filter(|(_, ((_, text), result))| {
            result
                .as_ref()
                .is_ok_and(|formatted| !keeps_bars(text, formatted))
        })
        .map(|(index, _)| index)
        .collect();
    if damaged.is_empty() {
        return Ok(results);
    }
    let sources: Vec<_> = damaged
        .iter()
        .filter_map(|index| files.get(*index).copied())
        .collect();
    let unbraced = format_mirrored(&sources, &[disabled, &[WHEN_BRACES]].concat())?;
    let retried: Vec<_> = sources
        .iter()
        .zip(&unbraced)
        .map(|((path, text), result)| (*path, result.as_deref().unwrap_or(text)))
        .collect();
    let braced = format_mirrored(&retried, disabled)?;
    for (((index, (path, text)), unbraced), braced) in
        damaged.into_iter().zip(sources).zip(unbraced).zip(braced)
    {
        if let Some(slot) = results.get_mut(index) {
            *slot = unbraced.and_then(|unbraced| {
                if !keeps_bars(text, &unbraced) {
                    bail!("ktlint would remove text from {}", path.display());
                }
                Ok(braced
                    .ok()
                    .filter(|braced| keeps_bars(text, braced))
                    .unwrap_or(unbraced))
            });
        }
    }
    Ok(results)
}

fn format_mirrored(files: &[(&Path, &str)], disabled: &[&str]) -> Result<Vec<Result<String>>> {
    let mirror = Mirror::new(files)?;
    let mut configs = BTreeSet::new();
    for (path, _) in files {
        configs.extend(
            std::path::absolute(path)?
                .ancestors()
                .skip(1)
                .map(|dir| dir.join(".editorconfig")),
        );
    }
    for config in configs.iter().filter(|config| config.is_file()) {
        mirror.copy(config)?;
    }
    if !disabled.is_empty() {
        let rules: String = disabled
            .iter()
            .flat_map(|rule| ["ktlint_standard_", rule, " = disabled\n"])
            .collect();
        let settings = format!("\n[*.{{kt,kts}}]\n{rules}");
        let folders: BTreeSet<_> = mirror.targets.iter().filter_map(|t| t.parent()).collect();
        for folder in folders {
            mirror.append(&folder.join(".editorconfig"), &settings)?;
        }
    }
    let cwd = mirror.cwd();
    let reports = mirror
        .batches()
        .into_iter()
        .map(|range| format_chunk(&cwd, mirror.relative.get(range).unwrap_or_default()))
        .collect::<Result<Vec<_>>>()?;
    let roots = [mirror.root().to_path_buf(), mirror.root().canonicalize()?];
    let mut invalid = std::collections::HashMap::new();
    for report in reports.into_iter().flatten() {
        let reported = Path::new(&report.file);
        let target = roots
            .iter()
            .find_map(|root| reported.strip_prefix(root).ok())
            .map_or_else(|| mirror.common.join(reported), Path::to_path_buf);
        if let Some(error) = report
            .errors
            .into_iter()
            .find(|error| error.rule.is_empty())
        {
            drop(invalid.insert(target, error));
        }
    }
    Ok(files
        .iter()
        .zip(&mirror.targets)
        .map(|((path, text), target)| {
            if let Some(error) = invalid.get(target) {
                bail!(
                    "ktlint failed on {}: {}:{}: {}",
                    path.display(),
                    error.line,
                    error.column,
                    error.message
                );
            }
            without_split_semicolons(path, text, &mirror.read(target)?)
        })
        .collect())
}

fn format_chunk(cwd: &Path, chunk: &[String]) -> Result<Vec<Report>> {
    let mut args = vec!["--format".to_owned()];
    args.extend(chunk.iter().cloned());
    lint_reports(args, cwd, crate::child::Limits::per_batch(chunk.len()))
}

fn lint_reports(
    rest: Vec<String>,
    cwd: &Path,
    limits: crate::child::Limits,
) -> Result<Vec<Report>> {
    let dir = tempfile::tempdir()?;
    let report = dir.path().join("ktlint.json");
    let mut args = vec![
        format!("--reporter=json,output={}", report.display()),
        "--log-level=error".to_owned(),
    ];
    args.extend(rest);
    let output = ktlint(&args, None, cwd, limits)?;
    let text = std::fs::read_to_string(&report).unwrap_or_default();
    if text.trim().is_empty() {
        if output.status.success() {
            return Ok(Vec::new());
        }
        bail!("ktlint failed: {}", failure(&output));
    }
    serde_json::from_str(&text).context("ktlint wrote an invalid JSON report")
}

#[derive(Debug, Deserialize)]
struct Report {
    file: String,
    errors: Vec<Error>,
}

#[derive(Debug, Deserialize)]
struct Error {
    line: usize,
    column: usize,
    message: String,
    rule: String,
}

fn run(root: &Path, files: &[PathBuf]) -> Result<Vec<Report>> {
    let mut reports = Vec::new();
    for chunk in files.chunks(256) {
        let args = chunk
            .iter()
            .map(|p| crate::engine::relative(root, p))
            .collect();
        reports.append(&mut lint_reports(
            args,
            root,
            crate::child::Limits::per_file(chunk.len()),
        )?);
    }
    Ok(reports)
}

pub(crate) fn fix(_root: &Path, files: &[PathBuf]) -> Fixed {
    corrected(files).unwrap_or_else(|error| Err(error).into())
}

fn corrected(files: &[PathBuf]) -> Result<Fixed> {
    let mut fixed = Fixed::default();
    if !available() {
        return Ok(fixed);
    }
    let texts: Vec<_> = files
        .iter()
        .filter_map(|file| Some((file.as_path(), std::fs::read_to_string(file).ok()?)))
        .collect();
    let sources: Vec<_> = texts
        .iter()
        .map(|(file, text)| (*file, text.as_str()))
        .collect();
    let changed: Vec<_> = sources
        .iter()
        .zip(format_all(&sources)?)
        .filter_map(|((file, text), result)| {
            let formatted = result.ok().filter(|formatted| formatted != text)?;
            Some((*file, *text, formatted))
        })
        .collect();
    let written: Vec<_> = changed
        .iter()
        .map(|(file, _, after)| (*file, after.as_str()))
        .collect();
    for ((file, before, after), again) in changed.iter().zip(format_all(&written)?) {
        if again.is_ok() {
            fixed.save([Corrected {
                path: file.to_path_buf(),
                before: before.as_bytes().to_vec(),
                after: after.as_bytes().to_vec(),
            }]);
        }
    }
    Ok(fixed)
}

pub(crate) fn lint(root: &Path, files: &[PathBuf]) -> Result<Vec<Found>> {
    if !available() {
        return Ok(Vec::new());
    }
    let mut found = Vec::new();
    for report in run(root, files)? {
        let path = crate::engine::relative(root, &root.join(&report.file));
        for error in report.errors {
            let rule = error.rule.replace(':', "/");
            found.push(Found {
                rule: format!("ktlint/{rule}"),
                severity: Severity::Error,
                path: path.clone(),
                line: error.line,
                column: error.column,
                end_line: error.line,
                end_column: error.column,
                message: error.message,
                fixes: Vec::new(),
            });
        }
    }
    Ok(found)
}
