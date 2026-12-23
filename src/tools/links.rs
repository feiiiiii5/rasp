use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use anyhow::{Result, bail};
use regex::Regex;
use serde::Deserialize;

use super::lint_cache::{Dependency, Linted};
use super::managed::{Archive, Asset, Tool};
use super::{Found, run_tool_with};
#[derive(Debug, Clone, serde::Deserialize, schemars::JsonSchema)]
#[serde(untagged)]
pub(crate) enum Setting {
    Text(String),
    Integer(i64),
    Float(f64),
}

impl std::fmt::Display for Setting {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Text(text) => f.write_str(text),
            Self::Integer(number) => write!(f, "{number}"),
            Self::Float(number) => write!(f, "{number}"),
        }
    }
}

#[derive(Debug, Clone, Default, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct LinksLint {
    #[serde(default)]
    online: bool,
    max_cache_age: Option<Setting>,
    max_concurrency: Option<Setting>,
    host_concurrency: Option<Setting>,
    host_request_interval: Option<Setting>,
    max_retries: Option<Setting>,
    timeout: Option<Setting>,
}
use crate::diagnostic::Severity;

impl LinksLint {
    pub(crate) const fn online(&self) -> bool {
        self.online
    }
}

pub(crate) static LYCHEE: Tool = Tool {
    name: "lychee",
    version: "0.24.2",
    env: "RASP_LYCHEE",
    assets: &[
        Asset {
            target: "linux-x86_64",
            url: "https://github.com/lycheeverse/lychee/releases/download/lychee-v0.24.2/lychee-x86_64-unknown-linux-musl.tar.gz",
            sha256: "73657a111819a30c47c08352896796f23d64e4eb2b3ed39b6d32149241566fc5",
            archive: Archive::TarGz,
            member: "lychee-x86_64-unknown-linux-musl/lychee",
        },
        Asset {
            target: "linux-aarch64",
            url: "https://github.com/lycheeverse/lychee/releases/download/lychee-v0.24.2/lychee-aarch64-unknown-linux-musl.tar.gz",
            sha256: "5d0b0e3aeab240f41920c633a6eaf97599be6eedda034b36e858ede7dba5e535",
            archive: Archive::TarGz,
            member: "lychee-aarch64-unknown-linux-musl/lychee",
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
#[expect(
    clippy::struct_field_names,
    reason = "the names are lychee's JSON keys"
)]
struct Report {
    #[serde(default)]
    success_map: BTreeMap<String, Vec<Entry>>,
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

const NO_ROOT_DIR: &str = "Cannot resolve root-relative link";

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

static NAMED_IN_COMMENT: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"\{\s*/\*\s*#?([^\s*]+)\s*\*/\s*\}").ok());

static MARKUP: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"\[([^\]]*)\]\([^)]*\)|<[^>]*>|\{[^}]*\}").ok());

fn heading_ids(text: &str, mdx: bool) -> HashSet<String> {
    let mut ids = HashSet::new();
    let mut slugs = HashMap::new();
    let mut fence: Option<&str> = None;
    for line in text.lines() {
        let line = line.trim_start();
        let ticks = line.len() - line.trim_start_matches(['`', '~']).len();
        if let Some(open) = fence {
            if line.starts_with(open) {
                fence = None;
            }
            continue;
        }
        if ticks >= 3 {
            fence = line.get(..ticks);
            continue;
        }
        let title = line.trim_start_matches('#');
        if title.len() == line.len() || !title.starts_with([' ', '\t']) {
            continue;
        }
        if let Some(named) = NAMED_IN_COMMENT
            .as_ref()
            .and_then(|regex| regex.captures(title))
            .and_then(|found| found.get(1))
        {
            _ = ids.insert(named.as_str().to_lowercase());
        } else if mdx && let Some(markup) = MARKUP.as_ref() {
            let slug: String = markup
                .replace_all(title, "$1")
                .trim()
                .trim_end_matches('#')
                .trim_end()
                .to_lowercase()
                .chars()
                .filter_map(|c| match c {
                    ' ' => Some('-'),
                    '-' | '_' => Some(c),
                    _ => c.is_alphanumeric().then_some(c),
                })
                .collect();
            let count = slugs.entry(slug.clone()).or_insert(0_usize);
            _ = ids.insert(if *count == 0 {
                slug
            } else {
                format!("{slug}-{count}")
            });
            *count += 1;
        }
    }
    ids
}

fn is_heading(url: &str, known: &mut HashMap<PathBuf, HashSet<String>>) -> bool {
    let Some((path, fragment)) = url::Url::parse(url).ok().and_then(|url| {
        Some((
            url.to_file_path().ok()?,
            decode(url.fragment()?).to_lowercase(),
        ))
    }) else {
        return false;
    };
    known
        .entry(path)
        .or_insert_with_key(|path| {
            let mdx = path.extension().is_some_and(|ext| ext == "mdx");
            std::fs::read_to_string(path).map_or_default(|text| heading_ids(&text, mdx))
        })
        .contains(&fragment)
}

pub(crate) fn lychee_args(options: &LinksLint, online: bool) -> Vec<String> {
    let mut args = Vec::new();
    if online || options.online {
        args.push("--cache".to_owned());
        let settings = [
            ("max-cache-age", &options.max_cache_age, "1d"),
            ("max-concurrency", &options.max_concurrency, "16"),
            ("host-concurrency", &options.host_concurrency, "4"),
            (
                "host-request-interval",
                &options.host_request_interval,
                "100ms",
            ),
            ("max-retries", &options.max_retries, "2"),
            ("timeout", &options.timeout, "20"),
        ];
        for (flag, value, default) in settings {
            let value = value
                .as_ref()
                .map_or_else(|| default.to_owned(), ToString::to_string);
            args.push(format!("--{flag}={value}"));
        }
    } else {
        args.push("--offline".to_owned());
    }
    args.extend(["--include-fragments", "--no-progress", "--format", "json"].map(str::to_owned));
    args
}

pub(crate) fn lint(
    root: &Path,
    files: &[PathBuf],
    options: &LinksLint,
    online: bool,
    track: bool,
) -> Result<Linted> {
    let mut base = lychee_args(options, online);
    if track {
        base.push("--verbose".to_owned());
    }
    let roots = crate::schema::fetch::root_file()?;
    let settings: Vec<_> = roots
        .iter()
        .map(|file| ("SSL_CERT_FILE", file.path()))
        .collect();
    let mut found = Vec::new();
    let mut headings = HashMap::new();
    let mut targets: BTreeMap<String, BTreeSet<(PathBuf, bool)>> = BTreeMap::new();
    let reports = tempfile::tempdir()?;
    let written = reports.path().join("report.json");
    base.push(format!("--output={}", written.display()));
    for chunk in files.chunks(256) {
        let mut args = base.clone();
        args.extend(
            chunk
                .iter()
                .map(|p| globset::escape(&crate::engine::relative(root, p))),
        );
        let output = run_tool_with(
            &LYCHEE,
            &args,
            &settings,
            None,
            Some(root),
            crate::child::Limits::per_file(chunk.len()),
        )?;
        let report = std::fs::read(&written)
            .ok()
            .and_then(|json| serde_json::from_slice::<Report>(&json).ok());
        let Some(report) = report else {
            bail!("lychee failed: {}", super::reason(&output));
        };
        std::fs::remove_file(&written)?;
        for (input, entries) in report.success_map.iter().chain(&report.error_map) {
            let checked = targets
                .entry(crate::engine::relative(root, &root.join(input)))
                .or_default();
            checked.extend(entries.iter().filter_map(|entry| {
                let url = url::Url::parse(&entry.url).ok()?;
                let path = url.to_file_path().ok()?;
                Some((path, url.fragment().is_some()))
            }));
        }
        for (input, entries) in report.error_map.into_iter().chain(report.timeout_map) {
            let path = crate::engine::relative(root, &root.join(&input));
            for entry in entries {
                let rule = rule(&entry.status.text);
                if entry.status.text.contains(NO_ROOT_DIR)
                    || rule == "links/missing-fragment" && is_heading(&entry.url, &mut headings)
                {
                    continue;
                }
                let (line, column) = entry
                    .span
                    .as_ref()
                    .map_or((1, 1), |span| (span.line, span.column));
                found.push(Found {
                    rule: rule.to_owned(),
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
    let mut seen: HashMap<(PathBuf, bool), Dependency> = HashMap::new();
    let deps = targets
        .into_iter()
        .map(|(input, checked)| {
            let observed = checked
                .into_iter()
                .map(|target| {
                    seen.entry(target)
                        .or_insert_with_key(|(path, content)| {
                            Dependency::observe(path.clone(), *content)
                        })
                        .clone()
                })
                .collect();
            (input, observed)
        })
        .collect();
    Ok(Linted {
        found,
        deps,
        failed: Vec::new(),
    })
}
