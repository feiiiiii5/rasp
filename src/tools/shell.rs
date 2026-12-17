use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use serde::Deserialize;

use super::managed::{Archive, Asset, Tool};
use super::{Found, run_tool};
use crate::config::FmtTable;
use crate::diagnostic::{Fix, Severity};

pub(crate) static SHFMT: Tool = Tool {
    name: "shfmt",
    version: "3.15.0",
    env: "RASP_SHFMT",
    assets: &[
        Asset {
            target: "linux-x86_64",
            url: "https://github.com/mvdan/sh/releases/download/v3.15.0/shfmt_v3.15.0_linux_amd64",
            sha256: "f2492d84c0608cccadabf7b1f94f0b669352f17c5d19ecac5f1418b6835f5e41",
            archive: Archive::Raw,
            member: "",
        },
        Asset {
            target: "linux-aarch64",
            url: "https://github.com/mvdan/sh/releases/download/v3.15.0/shfmt_v3.15.0_linux_arm64",
            sha256: "80d76b688845a088c186a33842ab92678de473535e8c4a52a8777d0c69bd435a",
            archive: Archive::Raw,
            member: "",
        },
        Asset {
            target: "macos-x86_64",
            url: "https://github.com/mvdan/sh/releases/download/v3.15.0/shfmt_v3.15.0_darwin_amd64",
            sha256: "443074cbeda9421d3733e33f2600f918f92a0e3386dfd012379a7c933f06e89d",
            archive: Archive::Raw,
            member: "",
        },
        Asset {
            target: "macos-aarch64",
            url: "https://github.com/mvdan/sh/releases/download/v3.15.0/shfmt_v3.15.0_darwin_arm64",
            sha256: "f47c095e05b61181986ae2043ff5025b6b7232ac194a75f519ab3f8e364653a9",
            archive: Archive::Raw,
            member: "",
        },
        Asset {
            target: "windows-x86_64",
            url: "https://github.com/mvdan/sh/releases/download/v3.15.0/shfmt_v3.15.0_windows_amd64.exe",
            sha256: "78a8d36b2e43fb791f47e34a8185f0252da0111dba89f86bc66482d0815859a5",
            archive: Archive::Raw,
            member: "",
        },
    ],
};

pub(crate) static SHELLCHECK: Tool = Tool {
    name: "shellcheck",
    version: "0.12.0",
    env: "RASP_SHELLCHECK",
    assets: &[
        Asset {
            target: "linux-x86_64",
            url: "https://github.com/koalaman/shellcheck/releases/download/v0.12.0/shellcheck-v0.12.0.linux.x86_64.tar.gz",
            sha256: "11b3672390576d2dc9d7172d52d51a90f917100b07e0f840a1a96bcc6bc9294e",
            archive: Archive::TarGz,
            member: "shellcheck-v0.12.0/shellcheck",
        },
        Asset {
            target: "linux-aarch64",
            url: "https://github.com/koalaman/shellcheck/releases/download/v0.12.0/shellcheck-v0.12.0.linux.aarch64.tar.gz",
            sha256: "67c620344c90f87fe229844d537bc45499c9e6bb93efeb136d0ccf05b6f51aed",
            archive: Archive::TarGz,
            member: "shellcheck-v0.12.0/shellcheck",
        },
        Asset {
            target: "macos-x86_64",
            url: "https://github.com/koalaman/shellcheck/releases/download/v0.12.0/shellcheck-v0.12.0.darwin.x86_64.tar.gz",
            sha256: "5d7d970bb3b1f4bbc085bb832931732628969873df9e13678cd0204ab540fc65",
            archive: Archive::TarGz,
            member: "shellcheck-v0.12.0/shellcheck",
        },
        Asset {
            target: "macos-aarch64",
            url: "https://github.com/koalaman/shellcheck/releases/download/v0.12.0/shellcheck-v0.12.0.darwin.aarch64.tar.gz",
            sha256: "c014f7e5f766d68c9ce6f2cd322f8c2b7e531dc7ad7f008b30ec76b6d606a307",
            archive: Archive::TarGz,
            member: "shellcheck-v0.12.0/shellcheck",
        },
        Asset {
            target: "windows-x86_64",
            url: "https://github.com/koalaman/shellcheck/releases/download/v0.12.0/shellcheck-v0.12.0.zip",
            sha256: "42c9b96f4fe8a066c2895af28eb6ddfc95cc90ec17d0b7ddb8ced40237418507",
            archive: Archive::Zip,
            member: "shellcheck.exe",
        },
    ],
};

const SHFMT_FLAGS: &[(&str, &str)] = &[
    ("binary_next_line", "-bn"),
    ("switch_case_indent", "-ci"),
    ("space_redirects", "-sr"),
    ("keep_padding", "-kp"),
    ("func_next_line", "-fn"),
    ("simplify", "-s"),
    ("minify", "-mn"),
];

pub(crate) fn is_shell(name: &str) -> bool {
    let ext = name.rsplit_once('.').map_or("", |(_, ext)| ext);
    matches!(ext, "sh" | "bash" | "ksh" | "mksh" | "bats")
}

fn shfmt_args(table: &FmtTable) -> Result<Vec<String>> {
    let mut args = Vec::new();
    for (key, value) in table {
        if let Some((_, flag)) = SHFMT_FLAGS.iter().find(|(name, _)| name == key) {
            if value
                .as_bool()
                .with_context(|| format!("fmt.shell.{key} must be a boolean"))?
            {
                args.push((*flag).to_owned());
            }
            continue;
        }
        match key.as_str() {
            "indent" => {
                let width = value
                    .as_u64()
                    .with_context(|| "fmt.shell.indent must be a number")?;
                args.push(format!("-i={width}"));
            }
            "language_dialect" => {
                let dialect = value
                    .as_str()
                    .with_context(|| "fmt.shell.language_dialect must be a string")?;
                args.push(format!("-ln={dialect}"));
            }
            _ => bail!("unknown option fmt.shell.{key}"),
        }
    }
    Ok(args)
}

pub(crate) fn format(path: &Path, text: &str, table: &FmtTable) -> Result<String> {
    let mut args = shfmt_args(table)?;
    args.push(format!("--filename={}", path.display()));
    let output = run_tool(&SHFMT, &args, Some(text), path.parent())?;
    if !output.status.success() {
        bail!("{}", String::from_utf8_lossy(&output.stderr).trim());
    }
    Ok(String::from_utf8(output.stdout)?)
}

#[derive(Debug, Deserialize)]
struct Report {
    comments: Vec<Comment>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Comment {
    file: String,
    line: usize,
    end_line: usize,
    column: usize,
    end_column: usize,
    level: String,
    code: u32,
    message: String,
    fix: Option<CommentFix>,
}

#[derive(Debug, Deserialize)]
struct CommentFix {
    replacements: Vec<Replacement>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Replacement {
    line: usize,
    column: usize,
    end_line: usize,
    end_column: usize,
    #[serde(rename = "replacement")]
    text: String,
}

fn offset(text: &str, line: usize, column: usize) -> usize {
    let start = text
        .split_inclusive('\n')
        .take(line.saturating_sub(1))
        .map(str::len)
        .sum::<usize>();
    let rest = text.get(start..).unwrap_or("");
    start
        + rest
            .char_indices()
            .nth(column.saturating_sub(1))
            .map_or(rest.len(), |(at, _)| at)
}

pub(crate) fn lint(root: &Path, files: &[PathBuf]) -> Result<Vec<Found>> {
    let mut found = Vec::new();
    for chunk in files.chunks(256) {
        let mut args = vec!["--format=json1".to_owned()];
        args.extend(chunk.iter().map(|p| crate::engine::relative(root, p)));
        let output = run_tool(&SHELLCHECK, &args, None, Some(root))?;
        if output.status.code().is_none_or(|code| code > 1) {
            bail!(
                "shellcheck failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            );
        }
        let report: Report =
            serde_json::from_slice(&output.stdout).context("shellcheck printed invalid JSON")?;
        for comment in report.comments {
            let severity = match comment.level.as_str() {
                "error" | "warning" => Severity::Error,
                _ => Severity::Warn,
            };
            let source = std::fs::read_to_string(root.join(&comment.file)).unwrap_or_default();
            let edits = comment.fix.map_or_else(Vec::new, |fix| {
                fix.replacements
                    .into_iter()
                    .map(|r| Fix {
                        start: offset(&source, r.line, r.column),
                        end: offset(&source, r.end_line, r.end_column),
                        replacement: r.text,
                    })
                    .collect()
            });
            found.push(Found {
                rule: format!("shellcheck/SC{}", comment.code),
                severity,
                path: comment.file,
                line: comment.line,
                column: comment.column,
                end_line: comment.end_line,
                end_column: comment.end_column,
                message: comment.message,
                fixes: edits,
            });
        }
    }
    Ok(found)
}
