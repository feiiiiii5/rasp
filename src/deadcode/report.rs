use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::Write;

use anyhow::Result;
use serde_json::{Value as Json, json};

use crate::style::Style;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum Kind {
    Files,
    Dependencies,
    DevDependencies,
    OptionalPeerDependencies,
    Unlisted,
    Binaries,
    Unresolved,
    Exports,
    NsExports,
    Types,
    NsTypes,
    EnumMembers,
    NamespaceMembers,
    Duplicates,
    Cycles,
}

impl Kind {
    pub(crate) const ALL: [Self; 15] = [
        Self::Files,
        Self::Dependencies,
        Self::DevDependencies,
        Self::OptionalPeerDependencies,
        Self::Unlisted,
        Self::Binaries,
        Self::Unresolved,
        Self::Exports,
        Self::NsExports,
        Self::Types,
        Self::NsTypes,
        Self::EnumMembers,
        Self::NamespaceMembers,
        Self::Duplicates,
        Self::Cycles,
    ];

    pub(crate) const fn key(self) -> &'static str {
        match self {
            Self::Files => "files",
            Self::Dependencies => "dependencies",
            Self::DevDependencies => "devDependencies",
            Self::OptionalPeerDependencies => "optionalPeerDependencies",
            Self::Unlisted => "unlisted",
            Self::Binaries => "binaries",
            Self::Unresolved => "unresolved",
            Self::Exports => "exports",
            Self::NsExports => "nsExports",
            Self::Types => "types",
            Self::NsTypes => "nsTypes",
            Self::EnumMembers => "enumMembers",
            Self::NamespaceMembers => "namespaceMembers",
            Self::Duplicates => "duplicates",
            Self::Cycles => "cycles",
        }
    }

    pub(crate) const fn title(self) -> &'static str {
        match self {
            Self::Files => "Unused files",
            Self::Dependencies => "Unused dependencies",
            Self::DevDependencies => "Unused devDependencies",
            Self::OptionalPeerDependencies => "Referenced optional peerDependencies",
            Self::Unlisted => "Unlisted dependencies",
            Self::Binaries => "Unlisted binaries",
            Self::Unresolved => "Unresolved imports",
            Self::Exports => "Unused exports",
            Self::NsExports => "Exports in used namespace",
            Self::Types => "Unused exported types",
            Self::NsTypes => "Exported types in used namespace",
            Self::EnumMembers => "Unused exported enum members",
            Self::NamespaceMembers => "Unused exported namespace members",
            Self::Duplicates => "Duplicate exports",
            Self::Cycles => "Circular dependencies",
        }
    }

    pub(crate) fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.key() == key)
    }

    pub(crate) const fn default_on(self) -> bool {
        !matches!(self, Self::NsExports | Self::NsTypes | Self::Cycles)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Position {
    pub(crate) line: usize,
    pub(crate) col: usize,
    pub(crate) pos: usize,
}

#[derive(Debug, Clone)]
pub(crate) struct Issue {
    pub(crate) kind: Kind,
    pub(crate) file: String,
    pub(crate) name: String,
    pub(crate) namespace: Option<String>,
    pub(crate) symbol: Option<&'static str>,
    pub(crate) at: Option<Position>,
    pub(crate) group: Vec<(String, Option<Position>)>,
    pub(crate) warn: bool,
}

#[derive(Debug, Clone)]
pub(crate) struct Finding {
    pub(crate) lang: &'static str,
    pub(crate) file: String,
    pub(crate) line: usize,
    pub(crate) col: Option<usize>,
    pub(crate) last_line: usize,
    pub(crate) code: String,
    pub(crate) kind: String,
    pub(crate) name: String,
    pub(crate) message: String,
    pub(crate) confidence: Option<u8>,
}

impl Finding {
    pub(crate) const fn size(&self) -> usize {
        self.last_line.saturating_sub(self.line) + 1
    }

    pub(crate) fn text(&self, with_size: bool) -> String {
        let mut out = match self.col {
            Some(col) => format!(
                "{}:{}:{}: {} {}",
                self.file, self.line, col, self.code, self.message
            ),
            None if self.confidence.is_some() => {
                format!("{}:{}: {}", self.file, self.line, self.message)
            }
            None => format!(
                "{}:{}: {} {}",
                self.file, self.line, self.code, self.message
            ),
        };
        if let Some(confidence) = self.confidence {
            let size = if with_size {
                let size = self.size();
                format!(", {size} {}", if size == 1 { "line" } else { "lines" })
            } else {
                String::new()
            };
            _ = write!(out, " ({confidence}% confidence{size})");
        }
        out
    }

    pub(crate) fn whitelist(&self) -> String {
        if self.kind == "unreachable_code" {
            return format!("# {} ({}:{})", self.message, self.file, self.line);
        }
        let prefix = if matches!(self.kind.as_str(), "attribute" | "method" | "property") {
            "_."
        } else {
            ""
        };
        format!(
            "{prefix}{}  # unused {} ({}:{})",
            self.name, self.kind, self.file, self.line
        )
    }
}

#[derive(Debug, Default)]
pub(crate) struct Report {
    pub(crate) js: Option<Vec<Issue>>,
    pub(crate) findings: Vec<Finding>,
    pub(crate) langs: Vec<&'static str>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub(crate) enum Reporter {
    Symbols,
    Compact,
    Json,
    Markdown,
    Codeclimate,
    GithubActions,
    Whitelist,
}

impl Report {
    pub(crate) fn errors(&self) -> usize {
        self.js.iter().flatten().filter(|i| !i.warn).count() + self.findings.len()
    }

    pub(crate) fn total(&self) -> usize {
        self.js.as_ref().map_or(0, Vec::len) + self.findings.len()
    }
}

fn grouped(issues: &[Issue]) -> BTreeMap<Kind, Vec<&Issue>> {
    let mut map: BTreeMap<Kind, Vec<&Issue>> = BTreeMap::new();
    for issue in issues {
        map.entry(issue.kind).or_default().push(issue);
    }
    for list in map.values_mut() {
        list.sort_by(|a, b| {
            let key = |i: &Issue| (i.file.clone(), i.at.map_or((0, 0), |p| (p.line, p.col)));
            key(a).cmp(&key(b))
        });
    }
    map
}

fn location(issue: &Issue) -> String {
    issue.at.map_or_else(
        || issue.file.clone(),
        |at| format!("{}:{}:{}", issue.file, at.line, at.col),
    )
}

fn display_name(issue: &Issue) -> String {
    if issue.kind == Kind::Duplicates || issue.kind == Kind::Cycles {
        let joiner = if issue.kind == Kind::Cycles {
            " -> "
        } else {
            "|"
        };
        return issue
            .group
            .iter()
            .map(|(n, _)| n.as_str())
            .collect::<Vec<_>>()
            .join(joiner);
    }
    issue.name.clone()
}

fn symbols(out: &mut dyn Write, issues: &[Issue], style: Style) -> Result<()> {
    for (kind, list) in grouped(issues) {
        writeln!(
            out,
            "{}",
            style.bold(&format!("{} ({})", kind.title(), list.len()))
        )?;
        if kind == Kind::Files {
            for issue in list {
                writeln!(out, "{}", issue.file)?;
            }
            continue;
        }
        let rows: Vec<[String; 4]> = list
            .iter()
            .map(|i| {
                let loc = if matches!(kind, Kind::Binaries | Kind::Duplicates | Kind::Cycles) {
                    i.file.clone()
                } else {
                    location(i)
                };
                [
                    display_name(i),
                    i.namespace.clone().unwrap_or_default(),
                    i.symbol.map_or_default(str::to_owned),
                    loc,
                ]
            })
            .collect();
        let widths: Vec<usize> = (0..3)
            .map(|c| {
                rows.iter()
                    .map(|r| r.get(c).map_or(0, String::len))
                    .max()
                    .unwrap_or(0)
            })
            .collect();
        for row in rows {
            let mut line = String::new();
            for (cell, width) in row.iter().zip(&widths) {
                if *width > 0 {
                    _ = write!(line, "{cell:width$}  ");
                }
            }
            line.push_str(&style.dim(row.get(3).map_or("", String::as_str)));
            writeln!(out, "{}", line.trim_end())?;
        }
    }
    Ok(())
}

fn compact(out: &mut dyn Write, issues: &[Issue], style: Style) -> Result<()> {
    for (kind, list) in grouped(issues) {
        let mut by_file: BTreeMap<&str, Vec<String>> = BTreeMap::new();
        for issue in &list {
            let mut name = if kind == Kind::Duplicates {
                issue
                    .group
                    .iter()
                    .map(|(n, _)| n.clone())
                    .collect::<Vec<_>>()
                    .join(", ")
            } else {
                display_name(issue)
            };
            if let Some(ns) = &issue.namespace {
                _ = write!(name, " ({ns})");
            }
            by_file.entry(issue.file.as_str()).or_default().push(name);
        }
        writeln!(
            out,
            "{}",
            style.bold(&format!("{} ({})", kind.title(), by_file.len()))
        )?;
        for (file, names) in by_file {
            writeln!(out, "{file}: {}", names.join(", "))?;
        }
    }
    Ok(())
}

fn position_json(at: Option<Position>) -> Vec<(&'static str, Json)> {
    at.map_or_default(|at| {
        vec![
            ("line", json!(at.line)),
            ("col", json!(at.col)),
            ("pos", json!(at.pos)),
        ]
    })
}

pub(crate) fn js_json(issues: &[Issue]) -> Json {
    let mut files: Vec<String> = Vec::new();
    let mut rows: BTreeMap<String, serde_json::Map<String, Json>> = BTreeMap::new();
    for issue in issues {
        let row = rows.entry(issue.file.clone()).or_insert_with(|| {
            files.push(issue.file.clone());
            let mut map = serde_json::Map::new();
            drop(map.insert("file".to_owned(), json!(issue.file)));
            for kind in Kind::ALL {
                if !matches!(kind, Kind::NsExports | Kind::NsTypes | Kind::Cycles) {
                    drop(map.insert(kind.key().to_owned(), json!([])));
                }
            }
            for key in ["catalog", "catalogReferences", "subpaths"] {
                drop(map.insert(key.to_owned(), json!([])));
            }
            map
        });
        let entry = if issue.kind == Kind::Duplicates {
            Json::Array(
                issue
                    .group
                    .iter()
                    .map(|(name, at)| {
                        let mut m = serde_json::Map::new();
                        drop(m.insert("name".to_owned(), json!(name)));
                        for (k, v) in position_json(*at) {
                            drop(m.insert(k.to_owned(), v));
                        }
                        Json::Object(m)
                    })
                    .collect(),
            )
        } else {
            let mut m = serde_json::Map::new();
            if let Some(ns) = &issue.namespace {
                drop(m.insert("namespace".to_owned(), json!(ns)));
            }
            drop(m.insert("name".to_owned(), json!(display_name(issue))));
            for (k, v) in position_json(issue.at) {
                drop(m.insert(k.to_owned(), v));
            }
            Json::Object(m)
        };
        if let Some(Json::Array(list)) = row.get_mut(issue.kind.key()) {
            list.push(entry);
        } else {
            drop(row.insert(issue.kind.key().to_owned(), json!([entry])));
        }
    }
    let issues: Vec<Json> = files
        .iter()
        .filter_map(|f| rows.remove(f))
        .map(Json::Object)
        .collect();
    json!({ "issues": issues })
}

fn finding_json(finding: &Finding) -> Json {
    json!({
        "file": finding.file,
        "line": finding.line,
        "col": finding.col,
        "last_line": finding.last_line,
        "code": finding.code,
        "kind": finding.kind,
        "name": finding.name,
        "message": finding.message,
        "confidence": finding.confidence,
    })
}

fn markdown(out: &mut dyn Write, report: &Report) -> Result<()> {
    writeln!(out, "# Dead code report\n")?;
    if let Some(issues) = &report.js {
        for (kind, list) in grouped(issues) {
            writeln!(out, "## {} ({})\n", kind.title(), list.len())?;
            if kind == Kind::Files {
                for issue in list {
                    writeln!(out, "* {}", issue.file)?;
                }
            } else {
                writeln!(
                    out,
                    "| Name | Location | Severity |\n| :--- | :--- | :--- |"
                )?;
                for issue in list {
                    writeln!(
                        out,
                        "| {} | {} | {} |",
                        display_name(issue),
                        location(issue),
                        if issue.warn { "warn" } else { "error" }
                    )?;
                }
            }
            writeln!(out)?;
        }
    }
    let mut by_lang: BTreeMap<&str, Vec<&Finding>> = BTreeMap::new();
    for finding in &report.findings {
        by_lang.entry(finding.lang).or_default().push(finding);
    }
    for (lang, list) in by_lang {
        writeln!(out, "## {lang} ({})\n", list.len())?;
        writeln!(
            out,
            "| Name | Kind | Location | Confidence |\n| :--- | :--- | :--- | :--- |"
        )?;
        for f in list {
            writeln!(
                out,
                "| {} | {} | {}:{} | {} |",
                f.name,
                f.kind,
                f.file,
                f.line,
                f.confidence
                    .map_or_else(|| "-".to_owned(), |c| format!("{c}%"))
            )?;
        }
        writeln!(out)?;
    }
    Ok(())
}

fn fingerprint(parts: &[&str]) -> String {
    use sha2::Digest as _;
    let mut hasher = sha2::Sha256::new();
    for part in parts {
        hasher.update(part.as_bytes());
        hasher.update([0]);
    }
    hasher
        .finalize()
        .iter()
        .take(16)
        .fold(String::new(), |mut s, b| {
            _ = write!(s, "{b:02x}");
            s
        })
}

fn codeclimate(report: &Report) -> Json {
    let mut list = Vec::new();
    for issue in report.js.iter().flatten() {
        let name = display_name(issue);
        list.push(json!({
            "type": "issue",
            "check_name": issue.kind.title(),
            "description": format!("{}: {}", issue.kind.title(), name),
            "categories": ["Bug Risk"],
            "location": {"path": issue.file, "lines": {"begin": issue.at.map_or(1, |a| a.line)}},
            "fingerprint": fingerprint(&[issue.kind.key(), &issue.file, &name]),
            "severity": if issue.warn { "minor" } else { "major" },
        }));
    }
    for f in &report.findings {
        list.push(json!({
            "type": "issue",
            "check_name": f.code,
            "description": f.message,
            "categories": ["Bug Risk"],
            "location": {"path": f.file, "lines": {"begin": f.line, "end": f.last_line}},
            "fingerprint": fingerprint(&[&f.code, &f.file, &f.name]),
            "severity": "major",
        }));
    }
    Json::Array(list)
}

fn escape_property(value: &str) -> String {
    value
        .replace('%', "%25")
        .replace('\r', "%0D")
        .replace('\n', "%0A")
        .replace(':', "%3A")
        .replace(',', "%2C")
}

fn github(out: &mut dyn Write, report: &Report) -> Result<()> {
    for issue in report.js.iter().flatten() {
        let level = if issue.warn { "warning" } else { "error" };
        let mut props = format!("file={}", escape_property(&issue.file));
        if let Some(at) = issue.at {
            _ = write!(props, ",line={},col={}", at.line, at.col);
        }
        writeln!(
            out,
            "::{level} {props},title={}::{}",
            escape_property(issue.kind.title()),
            display_name(issue).replace('%', "%25").replace('\n', "%0A")
        )?;
    }
    for f in &report.findings {
        let mut props = format!(
            "file={},line={},endLine={}",
            escape_property(&f.file),
            f.line,
            f.last_line
        );
        if let Some(col) = f.col {
            _ = write!(props, ",col={col}");
        }
        writeln!(
            out,
            "::error {props},title={}::{}",
            escape_property(&f.code),
            f.message.replace('\n', "%0A")
        )?;
    }
    Ok(())
}

pub(crate) fn render(
    out: &mut dyn Write,
    report: &Report,
    reporter: Reporter,
    sort_by_size: bool,
) -> Result<()> {
    let style = Style::stdout();
    match reporter {
        Reporter::Json => {
            let mut root = serde_json::Map::new();
            if let Some(issues) = &report.js {
                drop(root.insert("js".to_owned(), js_json(issues)));
            }
            for lang in &report.langs {
                if *lang == "js" {
                    continue;
                }
                let list: Vec<Json> = report
                    .findings
                    .iter()
                    .filter(|f| f.lang == *lang)
                    .map(finding_json)
                    .collect();
                drop(root.insert((*lang).to_owned(), Json::Array(list)));
            }
            writeln!(
                out,
                "{}",
                serde_json::to_string_pretty(&Json::Object(root))?
            )?;
        }
        Reporter::Markdown => markdown(out, report)?,
        Reporter::Codeclimate => writeln!(
            out,
            "{}",
            serde_json::to_string_pretty(&codeclimate(report))?
        )?,
        Reporter::GithubActions => github(out, report)?,
        Reporter::Symbols | Reporter::Compact | Reporter::Whitelist => {
            if let Some(issues) = &report.js {
                if reporter == Reporter::Compact {
                    compact(out, issues, style)?;
                } else {
                    symbols(out, issues, style)?;
                }
            }
            let mut findings: Vec<&Finding> = report.findings.iter().collect();
            if sort_by_size {
                findings.sort_by(|a, b| {
                    (a.size(), a.file.to_lowercase(), a.line).cmp(&(
                        b.size(),
                        b.file.to_lowercase(),
                        b.line,
                    ))
                });
            }
            for finding in findings {
                if reporter == Reporter::Whitelist && finding.lang == "python" {
                    writeln!(out, "{}", finding.whitelist())?;
                } else {
                    writeln!(out, "{}", finding.text(sort_by_size))?;
                }
            }
        }
    }
    Ok(())
}
