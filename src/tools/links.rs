use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Result, bail};
use serde::Deserialize;

use super::managed::{Archive, Asset, Tool};
use super::{Found, run_tool};
use crate::diagnostic::Severity;

pub(crate) static LYCHEE: Tool = Tool {
    name: "lychee",
    version: "0.24.2",
    env: "RASP_LYCHEE",
    assets: &[
        Asset {
            target: "linux-x86_64",
            url: "https://github.com/lycheeverse/lychee/releases/download/lychee-v0.24.2/lychee-x86_64-unknown-linux-gnu.tar.gz",
            sha256: "1f4e0ef7f6554a6ed33dd7ac144fb2e1bbed98598e7af973042fc5cd43951c9a",
            archive: Archive::TarGz,
            member: "lychee-x86_64-unknown-linux-gnu/lychee",
        },
        Asset {
            target: "linux-aarch64",
            url: "https://github.com/lycheeverse/lychee/releases/download/lychee-v0.24.2/lychee-aarch64-unknown-linux-gnu.tar.gz",
            sha256: "91a7bd65685da41b90ccb9bc867a3d649a7818042dae04ff405e55a25bddee4c",
            archive: Archive::TarGz,
            member: "lychee-aarch64-unknown-linux-gnu/lychee",
        },
        Asset {
            target: "macos-x86_64",
            url: "https://github.com/lycheeverse/lychee/releases/download/lychee-v0.24.2/lychee-x86_64-apple-darwin.tar.gz",
            sha256: "887503a9cff667d322b8d0892b40bf49976eb9507af8483220a3706cdad55978",
            archive: Archive::TarGz,
            member: "lychee-x86_64-apple-darwin/lychee",
        },
        Asset {
            target: "macos-aarch64",
            url: "https://github.com/lycheeverse/lychee/releases/download/lychee-v0.24.2/lychee-aarch64-apple-darwin.tar.gz",
            sha256: "c9d3740ea2d891854d37116c9fba840f37b6e7c89d330e7db84ac333631c4977",
            archive: Archive::TarGz,
            member: "lychee-aarch64-apple-darwin/lychee",
        },
        Asset {
            target: "windows-x86_64",
            url: "https://github.com/lycheeverse/lychee/releases/download/lychee-v0.24.2/lychee-x86_64-pc-windows-msvc.zip",
            sha256: "32975d1493ee1a975d6bb41e4fb56fe419cb442ded628bb772ba2e614acfacad",
            archive: Archive::Zip,
            member: "lychee-x86_64-pc-windows-msvc/lychee.exe",
        },
    ],
};

pub(crate) fn is_markdown(name: &str) -> bool {
    name.rsplit_once('.')
        .is_some_and(|(_, ext)| matches!(ext, "md" | "markdown" | "mdx"))
}

#[derive(Deserialize)]
struct Report {
    error_map: BTreeMap<String, Vec<Entry>>,
    #[serde(default)]
    timeout_map: BTreeMap<String, Vec<Entry>>,
}

#[derive(Deserialize)]
struct Entry {
    url: String,
    status: Status,
    span: Option<Span>,
}

#[derive(Deserialize)]
struct Status {
    text: String,
}

#[derive(Deserialize)]
struct Span {
    line: usize,
    column: usize,
}

fn rule(status: &str) -> &'static str {
    if status.starts_with("File not found") {
        "links/missing-file"
    } else if status.starts_with("Cannot find fragment") {
        "links/missing-fragment"
    } else {
        "links/broken"
    }
}

fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while let Some(&byte) = bytes.get(i) {
        let hex = bytes
            .get(i + 1..i + 3)
            .and_then(|h| std::str::from_utf8(h).ok())
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        if let (b'%', Some(value)) = (byte, hex) {
            out.push(value);
            i += 3;
        } else {
            out.push(byte);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn target(root: &Path, url: &str) -> String {
    url.strip_prefix("file://").map_or_else(
        || url.to_owned(),
        |path| {
            let path = decode(path.trim_start_matches('/'));
            let path = if cfg!(windows) {
                PathBuf::from(path)
            } else {
                PathBuf::from(format!("/{path}"))
            };
            crate::engine::relative(root, &path)
        },
    )
}

pub(crate) fn lint(root: &Path, files: &[PathBuf]) -> Result<Vec<Found>> {
    let mut found = Vec::new();
    for chunk in files.chunks(256) {
        let mut args = vec![
            "--offline".to_owned(),
            "--include-fragments".to_owned(),
            "--no-progress".to_owned(),
            "--format".to_owned(),
            "json".to_owned(),
        ];
        args.extend(chunk.iter().map(|p| crate::engine::relative(root, p)));
        let output = run_tool(&LYCHEE, &args, None, Some(root))?;
        let Ok(report) = serde_json::from_slice::<Report>(&output.stdout) else {
            bail!(
                "lychee failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            );
        };
        for (input, entries) in report.error_map.into_iter().chain(report.timeout_map) {
            let path = crate::engine::relative(root, &root.join(&input));
            for entry in entries {
                let (line, column) = entry
                    .span
                    .as_ref()
                    .map_or((1, 1), |span| (span.line, span.column));
                found.push(Found {
                    rule: rule(&entry.status.text).to_owned(),
                    severity: Severity::Error,
                    path: path.clone(),
                    line,
                    column,
                    end_line: line,
                    end_column: column,
                    message: format!(
                        "{}: {}",
                        entry.status.text.trim_end_matches('.'),
                        target(root, &entry.url)
                    ),
                    fixes: Vec::new(),
                });
            }
        }
    }
    Ok(found)
}
