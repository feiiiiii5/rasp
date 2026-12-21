use std::collections::BTreeSet;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::OnceLock;

use anyhow::{Context as _, Result, bail};
use serde::Deserialize;

use super::Found;
use super::managed::{Archive, Asset, Tool};
use super::mirror::Mirror;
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

pub(crate) const JVM_LOGS_TO_STDERR: [&str; 2] = ["-Xlog:disable", "-Xlog:all=warning:stderr"];

fn ktlint(args: &[String], stdin: Option<&str>, dir: &Path) -> Result<Output> {
    let java = java().context("ktlint needs Java; install a JDK or set JAVA_HOME or RASP_JAVA")?;
    let jar = KTLINT.binary()?;
    let mut child = Command::new(java)
        .args(JVM_LOGS_TO_STDERR)
        .arg("-jar")
        .arg(&jar)
        .args(args)
        .current_dir(dir)
        .stdin(if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("cannot run {}", java.display()))?;
    let writer = stdin.zip(child.stdin.take()).map(|(text, mut pipe)| {
        let text = text.to_owned();
        std::thread::spawn(move || pipe.write_all(text.as_bytes()))
    });
    let output = child.wait_with_output()?;
    if let Some(writer) = writer {
        drop(writer.join());
    }
    Ok(output)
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
        text
    }
}

pub(crate) fn format(path: &Path, text: &str) -> Result<String> {
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    let args = [
        "--stdin".to_owned(),
        "--format".to_owned(),
        format!("--stdin-path={}", path.display()),
        "--log-level=error".to_owned(),
    ];
    let output = ktlint(&args, Some(text), dir)?;
    if output.stdout.is_empty() && !output.status.success() {
        bail!("ktlint failed on {}: {}", path.display(), failure(&output));
    }
    Ok(String::from_utf8(output.stdout)?)
}

pub(crate) fn format_all(files: &[(&Path, &str)]) -> Result<Vec<Result<String>>> {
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
        .map(|((path, _), target)| {
            if let Some(error) = invalid.get(target) {
                bail!(
                    "ktlint failed on {}: {}:{}: {}",
                    path.display(),
                    error.line,
                    error.column,
                    error.message
                );
            }
            mirror.read(target)
        })
        .collect())
}

fn format_chunk(cwd: &Path, chunk: &[String]) -> Result<Vec<Report>> {
    let mut args = vec!["--format".to_owned()];
    args.extend(chunk.iter().cloned());
    lint_reports(args, cwd)
}

fn lint_reports(rest: Vec<String>, cwd: &Path) -> Result<Vec<Report>> {
    let dir = tempfile::tempdir()?;
    let report = dir.path().join("ktlint.json");
    let mut args = vec![
        format!("--reporter=json,output={}", report.display()),
        "--log-level=error".to_owned(),
    ];
    args.extend(rest);
    let output = ktlint(&args, None, cwd)?;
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

fn run(root: &Path, files: &[PathBuf], fix: bool) -> Result<Vec<Report>> {
    let mut reports = Vec::new();
    for chunk in files.chunks(256) {
        let mut args = Vec::new();
        if fix {
            args.push("--format".to_owned());
        }
        args.extend(chunk.iter().map(|p| crate::engine::relative(root, p)));
        reports.append(&mut lint_reports(args, root)?);
    }
    Ok(reports)
}

pub(crate) fn fix(root: &Path, files: &[PathBuf]) -> Result<usize> {
    if !available() {
        return Ok(0);
    }
    let before: Vec<_> = files.iter().map(|f| std::fs::read(f).ok()).collect();
    drop(run(root, files, true)?);
    Ok(files
        .iter()
        .zip(before)
        .filter(|(file, old)| std::fs::read(file).ok() != *old)
        .count())
}

pub(crate) fn lint(root: &Path, files: &[PathBuf]) -> Result<Vec<Found>> {
    if !available() {
        return Ok(Vec::new());
    }
    let mut found = Vec::new();
    for report in run(root, files, false)? {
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
