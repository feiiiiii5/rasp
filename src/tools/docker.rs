use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use serde::Deserialize;

use super::managed::{Archive, Asset, Tool};
use super::{Found, run_tool};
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

#[derive(Debug, Deserialize)]
struct Finding {
    code: String,
    column: usize,
    file: String,
    level: String,
    line: usize,
    message: String,
}

pub(crate) fn lint(root: &Path, files: &[PathBuf]) -> Result<Vec<Found>> {
    let mut found = Vec::new();
    for chunk in files.chunks(256) {
        let mut args = vec!["--format=json".to_owned(), "--no-color".to_owned()];
        args.extend(chunk.iter().map(|p| crate::engine::relative(root, p)));
        let output = run_tool(
            &HADOLINT,
            &args,
            None,
            Some(root),
            crate::child::Limits::per_file(chunk.len()),
        )?;
        if output.stdout.is_empty() && !output.status.success() {
            bail!("hadolint failed: {}", super::reason(&output));
        }
        let findings = parse_findings(&output.stdout).context("hadolint printed invalid JSON")?;
        for finding in findings {
            let severity = match finding.level.as_str() {
                "error" | "warning" => Severity::Error,
                _ => Severity::Warn,
            };
            found.push(Found {
                rule: format!("hadolint/{}", finding.code),
                severity,
                path: finding.file,
                line: finding.line,
                column: finding.column,
                end_line: finding.line,
                end_column: finding.column,
                message: finding.message,
                fixes: Vec::new(),
            });
        }
    }
    Ok(found)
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
