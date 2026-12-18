use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::OnceLock;

use anyhow::{Context as _, Result, bail};
use serde::Deserialize;

use super::Found;
use super::managed::{Archive, Asset, Tool};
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

fn ktlint(args: &[String], stdin: Option<&str>, dir: &Path) -> Result<Output> {
    let java = java().context("ktlint needs Java; install a JDK or set JAVA_HOME or RASP_JAVA")?;
    let jar = KTLINT.binary()?;
    let mut child = Command::new(java)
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
        let mut args = vec!["--reporter=json".to_owned(), "--log-level=error".to_owned()];
        if fix {
            args.push("--format".to_owned());
        }
        args.extend(chunk.iter().map(|p| crate::engine::relative(root, p)));
        let output = ktlint(&args, None, root)?;
        if output.stdout.is_empty() {
            if output.status.success() {
                continue;
            }
            bail!("ktlint failed: {}", failure(&output));
        }
        let mut chunk: Vec<Report> =
            serde_json::from_slice(&output.stdout).context("ktlint printed invalid JSON")?;
        reports.append(&mut chunk);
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
