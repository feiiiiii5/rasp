use std::collections::BTreeSet;
use std::io::Write as _;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::OnceLock;

use anyhow::{Context as _, Result, bail};
use rayon::prelude::*;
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

const ARGS_BYTES: usize = if cfg!(windows) { 24_000 } else { 1_000_000 };

fn mirrored(path: &Path) -> PathBuf {
    path.components()
        .filter(|component| matches!(component, Component::Normal(_)))
        .collect()
}

fn common_dir(targets: &[PathBuf]) -> PathBuf {
    let mut common: Option<Vec<Component<'_>>> = None;
    for target in targets {
        let dir: Vec<_> = target
            .parent()
            .map_or_default(|dir| dir.components().collect());
        common = Some(match common {
            None => dir,
            Some(prefix) => prefix
                .into_iter()
                .zip(dir)
                .take_while(|(a, b)| a == b)
                .map(|(a, _)| a)
                .collect(),
        });
    }
    common.unwrap_or_default().into_iter().collect()
}

fn batches(paths: &[String]) -> Vec<Vec<String>> {
    let mut out: Vec<Vec<String>> = Vec::new();
    let mut bytes = 0;
    for path in paths {
        if out
            .last()
            .is_none_or(|batch| !batch.is_empty() && bytes + path.len() + 1 > ARGS_BYTES)
        {
            out.push(Vec::new());
            bytes = 0;
        }
        bytes += path.len() + 1;
        if let Some(batch) = out.last_mut() {
            batch.push(path.clone());
        }
    }
    out
}

pub(crate) fn format_all(files: &[(&Path, &str)]) -> Result<Vec<Result<String>>> {
    let mirror = tempfile::tempdir()?;
    let mut configs = BTreeSet::new();
    let mut targets = Vec::with_capacity(files.len());
    for (path, text) in files {
        let absolute = std::path::absolute(path)?;
        let target = mirrored(&absolute);
        let copy = mirror.path().join(&target);
        if let Some(dir) = copy.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(&copy, text)?;
        configs.extend(
            absolute
                .ancestors()
                .skip(1)
                .map(|dir| dir.join(".editorconfig")),
        );
        targets.push(target);
    }
    for config in configs.iter().filter(|config| config.is_file()) {
        let copy = mirror.path().join(mirrored(config));
        if let Some(dir) = copy.parent() {
            std::fs::create_dir_all(dir)?;
        }
        _ = std::fs::copy(config, copy)?;
    }
    let common = common_dir(&targets);
    let cwd = mirror.path().join(&common);
    let relative: Vec<String> = targets
        .iter()
        .map(|target| {
            target
                .strip_prefix(&common)
                .unwrap_or(target)
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    let reports = batches(&relative)
        .par_iter()
        .map(|chunk| format_chunk(&cwd, chunk))
        .collect::<Result<Vec<_>>>()?;
    let roots = [mirror.path().to_path_buf(), mirror.path().canonicalize()?];
    let mut invalid = std::collections::HashMap::new();
    for report in reports.into_iter().flatten() {
        let reported = Path::new(&report.file);
        let target = roots
            .iter()
            .find_map(|root| reported.strip_prefix(root).ok())
            .map_or_else(|| common.join(reported), Path::to_path_buf);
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
        .zip(&targets)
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
            Ok(std::fs::read_to_string(mirror.path().join(target))?)
        })
        .collect())
}

fn format_chunk(cwd: &Path, chunk: &[String]) -> Result<Vec<Report>> {
    let mut args = vec![
        "--format".to_owned(),
        "--reporter=json".to_owned(),
        "--log-level=error".to_owned(),
    ];
    args.extend(chunk.iter().cloned());
    let output = ktlint(&args, None, cwd)?;
    if output.stdout.is_empty() {
        if output.status.success() {
            return Ok(Vec::new());
        }
        bail!("ktlint failed: {}", failure(&output));
    }
    parse_reports(&output.stdout)
}

fn parse_reports(stdout: &[u8]) -> Result<Vec<Report>> {
    let text = String::from_utf8_lossy(stdout);
    let json = if text.starts_with('[') {
        text.as_ref()
    } else {
        text.match_indices("\n[")
            .next()
            .and_then(|(at, _)| text.get(at + 1..))
            .unwrap_or(&text)
    };
    serde_json::from_str(json).context("ktlint printed invalid JSON")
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
        let mut chunk = parse_reports(&output.stdout)?;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn batches_split_by_argument_bytes_and_keep_every_path() {
        let long = "a".repeat(ARGS_BYTES - 10);
        let paths = vec![long.clone(), long, "b.kt".to_owned()];
        let split = batches(&paths);
        assert_eq!(split.len(), 2);
        assert_eq!(split.concat(), paths);
        assert_eq!(batches(&[]), Vec::<Vec<String>>::new());
    }

    #[test]
    fn reports_after_log_lines_are_read() {
        let stdout = b"12:00:00.000 [main] ERROR KtlintCommandLine -- Format was not able to autocorrect all errors\n[\n {\"file\": \"A.kt\", \"errors\": [{\"line\": 1, \"column\": 2, \"message\": \"m\", \"rule\": \"r\"}]}\n]\n";
        let reports = parse_reports(stdout).unwrap();
        assert_eq!(reports.len(), 1);
        assert_eq!(
            reports.first().map(|report| report.file.as_str()),
            Some("A.kt")
        );
        assert_eq!(parse_reports(b"[\n]\n").unwrap().len(), 0);
    }

    #[test]
    fn common_dir_is_the_shared_parent() {
        let targets = [
            PathBuf::from("home/me/app/src/a/One.kt"),
            PathBuf::from("home/me/app/src/b/Two.kt"),
            PathBuf::from("home/me/app/src/Three.kt"),
        ];
        assert_eq!(common_dir(&targets), PathBuf::from("home/me/app/src"));
        assert_eq!(
            common_dir(&targets[..1]),
            PathBuf::from("home/me/app/src/a")
        );
    }
}
