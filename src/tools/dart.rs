use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::OnceLock;

use anyhow::{Context as _, Result, bail};
use serde::Deserialize;

use super::Found;
use super::tool_key::Key;
use crate::diagnostic::Severity;

pub(crate) fn is_dart(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, ext)| ext == "dart")
}

fn dart() -> Option<&'static PathBuf> {
    static FOUND: OnceLock<Option<PathBuf>> = OnceLock::new();
    FOUND
        .get_or_init(|| {
            if let Some(path) = std::env::var_os("RASP_DART") {
                return Some(PathBuf::from(path));
            }
            let names: &[&str] = if cfg!(windows) {
                &["dart.exe", "dart.bat"]
            } else {
                &["dart"]
            };
            std::env::split_paths(&std::env::var_os("PATH")?).find_map(|dir| {
                names
                    .iter()
                    .map(|name| dir.join(name))
                    .find(|path| path.is_file())
            })
        })
        .as_ref()
}

pub(crate) fn format_identity(key: &mut Key) -> Option<()> {
    let dart = dart()?;
    key.binary(dart)?;
    let bin = std::fs::canonicalize(dart).ok()?.parent()?.to_path_buf();
    let versions = [
        bin.join("..").join("version"),
        bin.join("cache").join("dart-sdk").join("version"),
    ];
    if !versions.iter().any(|version| version.is_file()) {
        return None;
    }
    key.files(versions);
    Some(())
}

pub(crate) fn available() -> bool {
    dart().is_some()
}

fn run(
    args: &[&str],
    stdin: Option<&str>,
    dir: &Path,
    limits: crate::child::Limits,
) -> Result<Output> {
    let dart = dart().context("the Dart SDK is not installed; install it or set RASP_DART")?;
    let mut command = Command::new(dart);
    _ = command.args(args).current_dir(dir);
    crate::child::output(&mut command, stdin, limits)
        .with_context(|| format!("cannot run {}", dart.display()))
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Pubspec {
    environment: BTreeMap<String, Option<String>>,
}

fn lower_bound(constraint: &str) -> Option<String> {
    let constraint = ['<', '>', '=', '^']
        .iter()
        .fold(constraint.to_owned(), |text, sign| {
            text.replace(&format!("{sign} "), &sign.to_string())
        });
    let version = constraint.split_whitespace().find_map(|part| {
        part.strip_prefix(">=")
            .or_else(|| part.strip_prefix(['^', '>']))
            .or_else(|| {
                part.starts_with(|c: char| c.is_ascii_digit())
                    .then_some(part)
            })
    })?;
    let mut numbers = version.split('.');
    let major: u32 = numbers.next()?.parse().ok()?;
    let minor: u32 = numbers.next()?.parse().ok()?;
    Some(format!("{major}.{minor}"))
}

fn language_version(path: &Path) -> Option<String> {
    let path = std::path::absolute(path).ok()?;
    let resolved = |dir: &Path| dir.join(".dart_tool/package_config.json").is_file();
    if path.ancestors().skip(1).any(resolved) {
        return None;
    }
    path.ancestors()
        .skip(1)
        .map(|dir| dir.join("pubspec.yaml"))
        .filter(|pubspec| pubspec.is_file())
        .find_map(|pubspec| {
            let text = crate::engine::read_text(pubspec).ok()?;
            let pubspec: Pubspec = serde_yaml_ng::from_str(&text).ok()?;
            lower_bound(pubspec.environment.get("sdk")?.as_deref()?)
        })
}

pub(crate) fn format(path: &Path, text: &str) -> Result<String> {
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    let mut args = vec![
        "format".to_owned(),
        "--output=show".to_owned(),
        format!("--stdin-name={}", path.display()),
    ];
    if let Some(version) = language_version(path) {
        args.push(format!("--language-version={version}"));
    }
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let output = run(&args, Some(text), dir, crate::child::Limits::per_file(1))?;
    if !output.status.success() {
        bail!("{}", super::reason_from(&output, "Could not format"));
    }
    Ok(String::from_utf8(output.stdout)?)
}

const TARGETS_PER_RUN: usize = 128;

fn package(file: &Path) -> Option<PathBuf> {
    file.ancestors()
        .skip(1)
        .find(|dir| dir.join("pubspec.yaml").is_file())
        .map(Path::to_path_buf)
}

pub(crate) fn fix(_: &Path, files: &[PathBuf]) -> Result<usize> {
    if !available() {
        return Ok(0);
    }
    let before: Vec<_> = files.iter().map(|f| std::fs::read(f).ok()).collect();
    let packages: BTreeSet<PathBuf> = files.iter().filter_map(|file| package(file)).collect();
    for package in packages {
        let output = run(
            &["fix", "--apply"],
            None,
            &package,
            crate::child::Limits::per_file(files.len()),
        )?;
        if !output.status.success() {
            bail!(
                "dart fix failed in {}: {}",
                package.display(),
                super::reason(&output)
            );
        }
    }
    Ok(files
        .iter()
        .zip(before)
        .filter(|(file, old)| std::fs::read(file).ok() != *old)
        .count())
}

fn fields(line: &str) -> Vec<String> {
    let mut fields = Vec::new();
    let mut field = String::new();
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => field.extend(chars.next()),
            '|' => fields.push(std::mem::take(&mut field)),
            _ => field.push(c),
        }
    }
    fields.push(field);
    fields
}

fn plain(path: &str) -> String {
    path.trim_start_matches(r"\\?\").to_ascii_lowercase()
}

fn locate(root: &Path, file: &str) -> PathBuf {
    let base = plain(&root.to_string_lossy());
    let full = plain(file);
    full.strip_prefix(&base).map_or_else(
        || PathBuf::from(file),
        |rest| {
            let tail = file.get(file.len() - rest.len()..).unwrap_or(rest);
            root.join(tail.trim_start_matches(['/', '\\']))
        },
    )
}

fn finding(root: &Path, line: &str) -> Option<Found> {
    let [severity, _, code, file, line_no, column, _, message] = &fields(line)[..] else {
        return None;
    };
    let line_no: usize = line_no.parse().ok()?;
    let column: usize = column.parse().ok()?;
    Some(Found {
        rule: format!("dart/{}", code.to_ascii_lowercase()),
        severity: if severity == "INFO" {
            Severity::Warn
        } else {
            Severity::Error
        },
        path: crate::engine::relative(root, &locate(root, file)),
        line: line_no,
        column,
        end_line: line_no,
        end_column: column,
        message: message.clone(),
        fixes: Vec::new(),
    })
}

fn analyzed(output: &Output) -> Result<String> {
    if !matches!(output.status.code(), Some(0..=3)) {
        bail!("dart analyze failed: {}", super::reason(output));
    }
    Ok(String::from_utf8_lossy(&output.stderr).into_owned()
        + &String::from_utf8_lossy(&output.stdout))
}

pub(crate) fn lint(root: &Path, files: &[PathBuf]) -> Result<Vec<Found>> {
    if !available() {
        return Ok(Vec::new());
    }
    let wanted: BTreeSet<String> = files
        .iter()
        .map(|file| crate::engine::relative(root, file))
        .collect();
    let targets: BTreeSet<PathBuf> = files
        .iter()
        .map(|file| package(file).unwrap_or_else(|| file.clone()))
        .collect();
    let targets: Vec<PathBuf> = targets.into_iter().collect();
    let mut found = Vec::new();
    let mut seen = BTreeSet::new();
    for chunk in targets.chunks(TARGETS_PER_RUN) {
        let mut args = vec!["analyze".to_owned(), "--format=machine".to_owned()];
        args.extend(chunk.iter().map(|target| target.display().to_string()));
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let output = run(
            &args,
            None,
            root,
            crate::child::Limits::per_file(files.len()),
        )?;
        let text = analyzed(&output)?;
        found.extend(
            text.lines()
                .filter(|line| seen.insert((*line).to_owned()))
                .filter_map(|line| finding(root, line))
                .filter(|item| wanted.contains(&item.path)),
        );
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::lower_bound;

    #[test]
    fn the_language_version_is_the_lower_bound_of_the_sdk_constraint() {
        for (constraint, version) in [
            ("^3.5.0", Some("3.5")),
            (">=2.12.0 <4.0.0", Some("2.12")),
            ("<4.0.0 >=2.17.6", Some("2.17")),
            (">=3.0.0-0 <4.0.0", Some("3.0")),
            (">3.1.0", Some("3.1")),
            (">= 3.0.0", Some("3.0")),
            ("< 4.0.0 >= 2.17.6", Some("2.17")),
            ("3.2.1", Some("3.2")),
            ("<4.0.0", None),
            ("any", None),
            ("", None),
        ] {
            assert_eq!(lower_bound(constraint).as_deref(), version, "{constraint}");
        }
    }
}
