use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use serde::Deserialize;

use super::lint_cache::Linted;
use super::managed::{Archive, Asset, Tool};
use super::{FileFailure, Found, run_bounded, run_tool, shell};
use crate::diagnostic::Severity;

pub(crate) static ACTIONLINT: Tool = Tool {
    name: "actionlint",
    version: "1.7.12",
    env: "RASP_ACTIONLINT",
    assets: &[
        Asset {
            target: "linux-x86_64",
            url: "https://github.com/rhysd/actionlint/releases/download/v1.7.12/actionlint_1.7.12_linux_amd64.tar.gz",
            sha256: "8aca8db96f1b94770f1b0d72b6dddcb1ebb8123cb3712530b08cc387b349a3d8",
            archive: Archive::TarGz,
            member: "actionlint",
        },
        Asset {
            target: "linux-aarch64",
            url: "https://github.com/rhysd/actionlint/releases/download/v1.7.12/actionlint_1.7.12_linux_arm64.tar.gz",
            sha256: "325e971b6ba9bfa504672e29be93c24981eeb1c07576d730e9f7c8805afff0c6",
            archive: Archive::TarGz,
            member: "actionlint",
        },
        Asset {
            target: "macos-x86_64",
            url: "https://github.com/rhysd/actionlint/releases/download/v1.7.12/actionlint_1.7.12_darwin_amd64.tar.gz",
            sha256: "5b44c3bc2255115c9b69e30efc0fecdf498fdb63c5d58e17084fd5f16324c644",
            archive: Archive::TarGz,
            member: "actionlint",
        },
        Asset {
            target: "macos-aarch64",
            url: "https://github.com/rhysd/actionlint/releases/download/v1.7.12/actionlint_1.7.12_darwin_arm64.tar.gz",
            sha256: "aba9ced2dee8d27fecca3dc7feb1a7f9a52caefa1eb46f3271ea66b6e0e6953f",
            archive: Archive::TarGz,
            member: "actionlint",
        },
        Asset {
            target: "windows-x86_64",
            url: "https://github.com/rhysd/actionlint/releases/download/v1.7.12/actionlint_1.7.12_windows_amd64.zip",
            sha256: "6e7241b51e6817ea6a047693d8e6fed13b31819c9a0dd6c5a726e1592d22f6e9",
            archive: Archive::Zip,
            member: "actionlint.exe",
        },
    ],
};

pub(crate) fn is_workflow(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("yml") || ext.eq_ignore_ascii_case("yaml"))
        && path
            .parent()
            .is_some_and(|dir| dir.ends_with(".github/workflows"))
}

#[derive(Debug, Deserialize)]
struct Finding {
    message: String,
    filepath: String,
    line: usize,
    column: usize,
    kind: String,
    end_column: usize,
}

pub(crate) fn lint(root: &Path, files: &[PathBuf]) -> Result<Linted> {
    let shellcheck = shell::SHELLCHECK.binary()?;
    let cores = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
    let rels: Vec<String> = files
        .iter()
        .map(|file| crate::engine::relative(root, file))
        .collect();
    let runs = run_bounded(rels.iter().collect(), cores, |rel| {
        lint_one(root, rel, &shellcheck)
    });
    let mut linted = Linted::from(Vec::new());
    for (rel, run) in rels.iter().zip(runs) {
        match run.map_err(|_| anyhow::anyhow!("actionlint panicked"))? {
            Ok(found) => linted.found.extend(found),
            Err(error) => {
                let stopped = error.downcast::<crate::child::Stopped>()?;
                linted.failed.push(FileFailure {
                    tool: ACTIONLINT.name,
                    path: rel.clone(),
                    reason: stopped.to_string(),
                });
            }
        }
    }
    Ok(linted)
}

fn lint_one(root: &Path, rel: &str, shellcheck: &Path) -> Result<Vec<Found>> {
    let args = vec![
        "-format={{json .}}".to_owned(),
        "-no-color".to_owned(),
        format!("-shellcheck={}", shellcheck.display()),
        rel.to_owned(),
    ];
    let output = run_tool(
        &ACTIONLINT,
        &args,
        None,
        Some(root),
        crate::child::Limits::per_file(1),
    )?;
    if output.status.code().is_none_or(|code| code > 1) {
        bail!("actionlint failed: {}", super::reason(&output));
    }
    let findings: Vec<Finding> =
        serde_json::from_slice(&output.stdout).context("actionlint printed invalid JSON")?;
    let text = crate::engine::read_text(root.join(rel)).unwrap_or_default();
    Ok(findings
        .into_iter()
        .map(|finding| at_first_use(&text, finding))
        .map(|finding| Found {
            rule: format!("actionlint/{}", finding.kind),
            severity: Severity::Error,
            path: finding.filepath,
            line: finding.line,
            column: finding.column,
            end_line: finding.line,
            end_column: finding.end_column,
            message: finding.message,
            fixes: Vec::new(),
        })
        .collect())
}

fn local_use(line: &str) -> Option<(usize, &str)> {
    let value = line
        .trim_start_matches([' ', '-'])
        .strip_prefix("uses:")?
        .trim_start();
    let column = line.len() - value.len() + 1;
    let value = value.split(" #").next()?.trim();
    value
        .trim_matches(['"', '\''])
        .starts_with("./")
        .then_some((column, value))
}

fn is_about_one_use(message: &str) -> bool {
    message.starts_with("missing input ")
        || message.contains("\" is not defined in ")
        || message.contains("\" is required by ")
}

fn at_first_use(text: &str, finding: Finding) -> Finding {
    if !matches!(finding.kind.as_str(), "action" | "workflow-call")
        || is_about_one_use(&finding.message)
    {
        return finding;
    }
    let Some((_, reported)) = text
        .lines()
        .nth(finding.line.saturating_sub(1))
        .and_then(local_use)
    else {
        return finding;
    };
    let first = text.lines().enumerate().find_map(|(index, line)| {
        let (column, value) = local_use(line)?;
        (value == reported).then_some((index + 1, column))
    });
    let Some((line, column)) = first else {
        return finding;
    };
    Finding {
        line,
        column,
        end_column: column + finding.end_column.saturating_sub(finding.column),
        ..finding
    }
}
