use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Result, bail};
use serde::Deserialize;

use super::managed::{Archive, Asset, Tool};
use super::{Found, run_tool};
use crate::diagnostic::Severity;

pub(crate) static MAGO: Tool = Tool {
    name: "mago",
    version: "1.66.3",
    env: "RASP_MAGO",
    assets: &[
        Asset {
            target: "linux-x86_64",
            url: "https://github.com/carthage-software/mago/releases/download/1.66.3/mago-1.66.3-x86_64-unknown-linux-gnu.tar.gz",
            sha256: "47cb86b2f31a8503580bd0228b409aee09c269378019a0979fab2987225033c8",
            archive: Archive::TarGz,
            member: "mago-1.66.3-x86_64-unknown-linux-gnu/mago",
        },
        Asset {
            target: "linux-aarch64",
            url: "https://github.com/carthage-software/mago/releases/download/1.66.3/mago-1.66.3-aarch64-unknown-linux-gnu.tar.gz",
            sha256: "94361da0f3e572a487ed59964168b9131d1c3028e6bfaa915b632655c71a0c2f",
            archive: Archive::TarGz,
            member: "mago-1.66.3-aarch64-unknown-linux-gnu/mago",
        },
        Asset {
            target: "macos-x86_64",
            url: "https://github.com/carthage-software/mago/releases/download/1.66.3/mago-1.66.3-x86_64-apple-darwin.tar.gz",
            sha256: "59580a1267bcbcbeca6e5559d1f3ec93c7b762d39a148f9df9ea252e913c7b02",
            archive: Archive::TarGz,
            member: "mago-1.66.3-x86_64-apple-darwin/mago",
        },
        Asset {
            target: "macos-aarch64",
            url: "https://github.com/carthage-software/mago/releases/download/1.66.3/mago-1.66.3-aarch64-apple-darwin.tar.gz",
            sha256: "df0f2a1c655227de7180c3b4d32d6d76552e39fe168976ca5c8d0b3e0dddb7ce",
            archive: Archive::TarGz,
            member: "mago-1.66.3-aarch64-apple-darwin/mago",
        },
        Asset {
            target: "windows-x86_64",
            url: "https://github.com/carthage-software/mago/releases/download/1.66.3/mago-1.66.3-x86_64-pc-windows-msvc.zip",
            sha256: "1ed2f9ff0eb15a6bf9b35868a9d8a6d45b97c6093e45cafebf57066d3aaf0c02",
            archive: Archive::Zip,
            member: "mago-1.66.3-x86_64-pc-windows-msvc/mago.exe",
        },
    ],
};

pub(crate) fn is_php(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, ext)| ext == "php")
}

fn workspace(root: &Path, file: &Path) -> PathBuf {
    file.ancestors()
        .skip(1)
        .take_while(|dir| dir.starts_with(root))
        .find(|dir| dir.join("mago.toml").is_file() || dir.join("composer.json").is_file())
        .unwrap_or(root)
        .to_path_buf()
}

pub(crate) fn format(path: &Path, text: &str) -> Result<String> {
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    let root = dir
        .ancestors()
        .find(|d| d.join("mago.toml").is_file())
        .unwrap_or(dir);
    let args = [
        "fmt".to_owned(),
        "--stdin-input".to_owned(),
        format!("--stdin-filepath={}", path.display()),
    ];
    let output = run_tool(
        &MAGO,
        &args,
        Some(text),
        Some(root),
        crate::child::Limits::per_file(1),
    )?;
    if !output.status.success() {
        bail!("{}", super::reason(&output));
    }
    Ok(String::from_utf8(output.stdout)?)
}

#[derive(Deserialize)]
struct Report {
    issues: Vec<Issue>,
}

#[derive(Deserialize)]
struct Issue {
    level: String,
    code: String,
    message: String,
    annotations: Vec<Annotation>,
}

#[derive(Deserialize)]
struct Annotation {
    kind: String,
    span: Span,
}

#[derive(Deserialize)]
struct Span {
    file_id: FileId,
    start: Position,
    end: Position,
}

#[derive(Deserialize)]
struct FileId {
    path: PathBuf,
}

#[derive(Deserialize)]
struct Position {
    line: usize,
    column: usize,
}

fn grouped(root: &Path, files: &[PathBuf]) -> BTreeMap<PathBuf, Vec<String>> {
    let mut groups: BTreeMap<PathBuf, Vec<String>> = BTreeMap::new();
    for file in files {
        let dir = workspace(root, file);
        let rel = crate::engine::relative(&dir, file);
        groups.entry(dir).or_default().push(rel);
    }
    groups
}

pub(crate) fn fix(root: &Path, files: &[PathBuf]) -> Result<usize> {
    let before: Vec<_> = files.iter().map(|f| std::fs::read(f).ok()).collect();
    for (dir, paths) in grouped(root, files) {
        for chunk in paths.chunks(256) {
            let mut args = vec!["lint".to_owned(), "--fix".to_owned()];
            args.extend(chunk.iter().cloned());
            let output = run_tool(
                &MAGO,
                &args,
                None,
                Some(&dir),
                crate::child::Limits::per_file(chunk.len()),
            )?;
            if output.status.code().is_none_or(|code| code > 1) {
                bail!("mago lint --fix failed: {}", super::reason(&output));
            }
        }
    }
    Ok(files
        .iter()
        .zip(before)
        .filter(|(file, old)| std::fs::read(file).ok() != *old)
        .count())
}

pub(crate) fn lint(root: &Path, files: &[PathBuf]) -> Result<Vec<Found>> {
    let mut found = Vec::new();
    for (dir, paths) in grouped(root, files) {
        for chunk in paths.chunks(256) {
            let mut args = vec![
                "lint".to_owned(),
                "--reporting-format".to_owned(),
                "json".to_owned(),
            ];
            args.extend(chunk.iter().cloned());
            let output = run_tool(
                &MAGO,
                &args,
                None,
                Some(&dir),
                crate::child::Limits::per_file(chunk.len()),
            )?;
            if output.status.success() && output.stdout.trim_ascii().is_empty() {
                continue;
            }
            let Ok(report) = serde_json::from_slice::<Report>(&output.stdout) else {
                bail!("mago lint failed: {}", super::reason(&output));
            };
            for issue in report.issues {
                let Some(annotation) = issue
                    .annotations
                    .iter()
                    .find(|a| a.kind == "Primary")
                    .or_else(|| issue.annotations.first())
                else {
                    continue;
                };
                let span = &annotation.span;
                found.push(Found {
                    rule: format!("mago/{}", issue.code),
                    severity: if matches!(issue.level.as_str(), "Error" | "Warning") {
                        Severity::Error
                    } else {
                        Severity::Warn
                    },
                    path: crate::engine::relative(root, &dir.join(&span.file_id.path)),
                    line: span.start.line,
                    column: span.start.column,
                    end_line: span.end.line,
                    end_column: span.end.column,
                    message: issue.message,
                    fixes: Vec::new(),
                });
            }
        }
    }
    Ok(found)
}
