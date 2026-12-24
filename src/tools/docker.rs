use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use serde::Deserialize;

use super::lint_cache::Linted;
use super::managed::{Archive, Asset, Tool};
use super::{Crashed, Found, run_tool};
use crate::diagnostic::Severity;
use crate::lang::Lang;

pub(crate) static HADOLINT: Tool = Tool {
    name: "hadolint",
    version: "2.16.1",
    env: "RASP_HADOLINT",
    assets: &[
        Asset {
            target: "linux-x86_64",
            url: "https://github.com/hadolint/hadolint/releases/download/v2.16.1/hadolint-linux-x86_64",
            sha256: "a61d39d96e6567f80066a978f37374116392ebae7024f1e09130eb1c96402244",
            archive: Archive::Raw,
            member: "",
        },
        Asset {
            target: "linux-aarch64",
            url: "https://github.com/hadolint/hadolint/releases/download/v2.16.1/hadolint-linux-arm64",
            sha256: "1456de767eff1cdd566a4a2f73d600f98d9f7af7e010212de98b40a02e02802e",
            archive: Archive::Raw,
            member: "",
        },
        Asset {
            target: "macos-x86_64",
            url: "https://github.com/hadolint/hadolint/releases/download/v2.16.1/hadolint-macos-x86_64",
            sha256: "a92fe0bfefe1d4aa5082c54ad051f1e9c8b5b21f0a9cfa475867ee1cd5882672",
            archive: Archive::Raw,
            member: "",
        },
        Asset {
            target: "macos-aarch64",
            url: "https://github.com/hadolint/hadolint/releases/download/v2.16.1/hadolint-macos-arm64",
            sha256: "9c04539bd0eb6306b07bb42431013ddc2099f3d3e2363449df11709008d61712",
            archive: Archive::Raw,
            member: "",
        },
        Asset {
            target: "windows-x86_64",
            url: "https://github.com/hadolint/hadolint/releases/download/v2.16.1/hadolint-windows-x86_64.exe",
            sha256: "5a6143afe4def7cab2d0f7deb1038171ee16095c2a020df648fdb75d541301da",
            archive: Archive::Raw,
            member: "",
        },
    ],
};

pub(crate) fn is_dockerfile(name: &str) -> bool {
    Lang::detect(name) == Lang::Dockerfile
}

pub(crate) fn may_be_image(name: &str) -> bool {
    name.starts_with("Dockerfile.") || name.starts_with("Containerfile.")
}

pub(crate) fn is_image(path: &Path, text: &str) -> bool {
    let name = path.file_name().and_then(|name| name.to_str());
    name.is_some_and(may_be_image)
        && text
            .lines()
            .find(|line| !line.trim().is_empty() && !line.starts_with('#'))
            .is_some_and(|line| {
                let mut words = line.split_whitespace();
                let starts = words.next().is_some_and(|word| {
                    ["FROM", "ARG"]
                        .iter()
                        .any(|start| word.eq_ignore_ascii_case(start))
                });
                starts && words.nth(1) != Some("import")
            })
}

#[derive(Debug, Deserialize)]
struct Finding {
    code: String,
    column: usize,
    file: String,
    level: String,
    line: usize,
    message: String,
}

pub(crate) fn lint(root: &Path, files: &[PathBuf]) -> Result<Linted> {
    super::lint_batches(HADOLINT.name, root, files, |rels| check(root, rels))
}

fn check(root: &Path, rels: &[String]) -> Result<Vec<Found>> {
    let mut args = ["--format=json", "--no-color", "--"]
        .map(str::to_owned)
        .to_vec();
    args.extend_from_slice(rels);
    let output = run_tool(
        &HADOLINT,
        &args,
        None,
        Some(root),
        crate::child::Limits::per_file(rels.len()),
    )?;
    if output.stdout.is_empty() && !output.status.success() {
        let reason = super::reason(&output);
        let crashed = String::from_utf8_lossy(&output.stderr).contains("HasCallStack");
        if crashed || output.status.code().is_none() {
            let first = reason.lines().next().unwrap_or_default();
            let message = match first.split_once(": ") {
                Some(("hadolint" | "hadolint.exe", message)) => message,
                _ => first,
            };
            return Err(Crashed(message.to_owned()).into());
        }
        bail!("hadolint failed: {reason}");
    }
    let findings = parse_findings(&output.stdout).context("hadolint printed invalid JSON")?;
    Ok(findings
        .into_iter()
        .map(|finding| Found {
            rule: format!("hadolint/{}", finding.code),
            severity: match finding.level.as_str() {
                "error" | "warning" => Severity::Error,
                _ => Severity::Warn,
            },
            path: finding.file,
            line: finding.line,
            column: finding.column,
            end_line: finding.line,
            end_column: finding.column,
            message: finding.message,
            fixes: Vec::new(),
        })
        .collect())
}

fn parse_findings(stdout: &[u8]) -> serde_json::Result<Vec<Finding>> {
    serde_json::from_slice(stdout).or_else(|err| {
        // A configured formatter can print its report before the compact JSON
        // requested on the command line. Only the last nonempty line is JSON.
        let Some(last) = stdout
            .rsplit(|&byte| byte == b'\n')
            .find(|line| !line.iter().all(u8::is_ascii_whitespace))
        else {
            return Err(err);
        };
        serde_json::from_slice(last).or(Err(err))
    })
}

#[cfg(test)]
mod tests {
    use super::parse_findings;

    #[test]
    fn hadolint_still_rejects_missing_or_truncated_json() {
        assert!(parse_findings(b"Dockerfile:2 DL3003 warning\n").is_err());
        assert!(parse_findings(b"[]\nDockerfile:2 DL3003 warning\n[{\n").is_err());
    }
}
