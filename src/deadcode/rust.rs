use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use regex::Regex;

use super::report::Finding;

const SECTIONS: &[&str] = &["dependencies", "dev-dependencies", "build-dependencies"];

#[derive(Debug)]
struct Dependency {
    key: String,
    section: String,
    target: Option<String>,
    line: usize,
}

fn manifest_root(start: &Path) -> Option<PathBuf> {
    let mut dir = Some(start);
    let mut found = None;
    while let Some(current) = dir {
        let manifest = current.join("Cargo.toml");
        if manifest.is_file() {
            let text = crate::engine::read_text(&manifest).unwrap_or_default();
            if text.contains("[workspace]") {
                return Some(current.to_path_buf());
            }
            if found.is_none() {
                found = Some(current.to_path_buf());
            }
        }
        dir = current.parent();
    }
    found
}

fn members(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(text) = crate::engine::read_text(root.join("Cargo.toml")) else {
        return out;
    };
    let Ok(doc) = text.parse::<toml::Table>() else {
        return out;
    };
    if doc.contains_key("package") {
        out.push(root.to_path_buf());
    }
    let workspace = doc.get("workspace").and_then(toml::Value::as_table);
    let excluded: Vec<PathBuf> = workspace
        .and_then(|w| w.get("exclude"))
        .and_then(toml::Value::as_array)
        .map_or_default(|a| {
            a.iter()
                .filter_map(toml::Value::as_str)
                .map(|s| root.join(s))
                .collect()
        });
    for pattern in workspace
        .and_then(|w| w.get("members"))
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(toml::Value::as_str)
    {
        if pattern.contains('*') {
            let regex = super::glob::compile(pattern);
            let base = root.join(super::glob::base_dir(pattern));
            let Ok(read) = std::fs::read_dir(&base) else {
                continue;
            };
            let mut dirs: Vec<PathBuf> = read.flatten().map(|e| e.path()).collect();
            dirs.sort();
            for dir in dirs {
                let rel = dir
                    .strip_prefix(root)
                    .unwrap_or(&dir)
                    .to_string_lossy()
                    .replace('\\', "/");
                if regex.as_ref().is_some_and(|r| r.is_match(&rel))
                    && dir.join("Cargo.toml").is_file()
                {
                    out.push(dir);
                }
            }
        } else if root.join(pattern).join("Cargo.toml").is_file() {
            out.push(root.join(pattern));
        }
    }
    out.retain(|m| !excluded.iter().any(|e| m.starts_with(e)));
    out.sort();
    out.dedup();
    out
}

fn line_of(text: &str, section_header: &str, key: &str) -> usize {
    let mut in_section = false;
    for (index, line) in text.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            in_section = trimmed == section_header;
            if let Some(rest) =
                trimmed.strip_prefix(section_header.strip_suffix(']').unwrap_or(section_header))
                && rest
                    .strip_prefix('.')
                    .is_some_and(|r| r.trim_end_matches(']') == key)
            {
                return index + 1;
            }
            continue;
        }
        if in_section {
            let name = trimmed
                .split(['=', ' ', '.'])
                .next()
                .unwrap_or("")
                .trim_matches('"');
            if name == key {
                return index + 1;
            }
        }
    }
    1
}

fn dependencies(text: &str) -> Vec<Dependency> {
    let Ok(doc) = text.parse::<toml::Table>() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut push = |table: &toml::Table, section: &str, target: Option<&str>| {
        for key in table.keys() {
            let header = target.map_or_else(
                || format!("[{section}]"),
                |t| format!("[target.{t}.{section}]"),
            );
            out.push(Dependency {
                key: key.clone(),
                section: section.to_owned(),
                target: target.map(str::to_owned),
                line: line_of(text, &header, key),
            });
        }
    };
    for section in SECTIONS {
        if let Some(table) = doc.get(*section).and_then(toml::Value::as_table) {
            push(table, section, None);
        }
    }
    if let Some(targets) = doc.get("target").and_then(toml::Value::as_table) {
        for (target, value) in targets {
            for section in SECTIONS {
                if let Some(table) = value.get(*section).and_then(toml::Value::as_table) {
                    push(table, section, Some(target));
                }
            }
        }
    }
    out
}

fn ignored(text: &str) -> BTreeSet<String> {
    let Ok(doc) = text.parse::<toml::Table>() else {
        return BTreeSet::new();
    };
    let mut out = BTreeSet::new();
    for table in ["package", "workspace"] {
        for tool in ["cargo-machete", "cargo-udeps", "cargo-shear"] {
            let list = doc
                .get(table)
                .and_then(|p| p.get("metadata"))
                .and_then(|m| m.get(tool))
                .and_then(|t| t.get("ignored"))
                .and_then(toml::Value::as_array);
            out.extend(
                list.into_iter()
                    .flatten()
                    .filter_map(toml::Value::as_str)
                    .map(str::to_owned),
            );
        }
    }
    out
}

fn lib_name(key: &str) -> String {
    key.replace('-', "_")
}

fn sources(dir: &Path, nested: &[PathBuf]) -> String {
    let mut text = String::new();
    let walker = ignore::WalkBuilder::new(dir)
        .hidden(false)
        .filter_entry(|e| e.file_name() != "target" && e.file_name() != ".git")
        .build();
    for entry in walker.flatten() {
        let path = entry.path();
        if nested
            .iter()
            .any(|n| n != dir && n.starts_with(dir) && path.starts_with(n))
        {
            continue;
        }
        if path.extension().is_some_and(|e| e == "rs")
            && let Ok(content) = std::fs::read_to_string(path)
        {
            text.push_str(&content);
            text.push('\n');
        }
    }
    text
}

pub(crate) fn analyze(start: &Path, cwd: &Path) -> Result<Vec<Finding>> {
    let Some(root) = manifest_root(start) else {
        return Ok(Vec::new());
    };
    let root_text = crate::engine::read_text(root.join("Cargo.toml")).unwrap_or_default();
    let workspace_ignored = ignored(&root_text);
    let packages = members(&root);
    let mut findings = Vec::new();
    for dir in &packages {
        let manifest = dir.join("Cargo.toml");
        let text = crate::engine::read_text(&manifest)
            .with_context(|| format!("cannot read {}", manifest.display()))?;
        let deps = dependencies(&text);
        if deps.is_empty() {
            continue;
        }
        let skip = ignored(&text);
        let code = sources(dir, &packages);
        let idents: BTreeMap<String, String> = deps
            .iter()
            .map(|d| (d.key.clone(), lib_name(&d.key)))
            .collect();
        let alternation = idents
            .values()
            .map(|i| regex::escape(i))
            .collect::<Vec<_>>()
            .join("|");
        let path_use = Regex::new(&format!(r"(?:^|[^A-Za-z0-9_:$])({alternation})\s*::"))?;
        let item_use = Regex::new(&format!(r"\b(?:use|crate)\s+::?\s*({alternation})\b"))?;
        let mut used: BTreeSet<&str> = BTreeSet::new();
        for regex in [&path_use, &item_use] {
            for capture in regex.captures_iter(&code) {
                if let Some(m) = capture.get(1) {
                    _ = used.insert(m.as_str());
                }
            }
        }
        let rel = manifest
            .strip_prefix(cwd)
            .unwrap_or(&manifest)
            .to_string_lossy()
            .replace('\\', "/");
        let mut reported = BTreeSet::new();
        for dep in &deps {
            let ident = idents.get(&dep.key).map_or("", String::as_str);
            if used.contains(ident)
                || skip.contains(&dep.key)
                || workspace_ignored.contains(&dep.key)
            {
                continue;
            }
            if !reported.insert((dep.key.clone(), dep.section.clone(), dep.target.clone())) {
                continue;
            }
            let section = dep.target.as_ref().map_or_else(
                || dep.section.clone(),
                |t| format!("target.{t}.{}", dep.section),
            );
            findings.push(Finding {
                lang: "rust",
                file: rel.clone(),
                line: dep.line,
                col: None,
                last_line: dep.line,
                code: "unused-dependency".to_owned(),
                kind: dep.section.clone(),
                name: dep.key.clone(),
                message: format!("unused dependency '{}' in [{section}]", dep.key),
                confidence: None,
            });
        }
    }
    Ok(findings)
}

pub(crate) fn fix(findings: &[Finding], cwd: &Path) -> Result<usize> {
    let mut by_file: BTreeMap<&str, Vec<&Finding>> = BTreeMap::new();
    for finding in findings.iter().filter(|f| f.lang == "rust") {
        by_file
            .entry(finding.file.as_str())
            .or_default()
            .push(finding);
    }
    let mut removed = 0;
    for (file, list) in by_file {
        let path = cwd.join(file);
        let text = crate::engine::read_text(&path)?;
        let mut doc: toml_edit::DocumentMut = text.parse()?;
        for finding in list {
            let section = finding
                .message
                .rsplit('[')
                .next()
                .unwrap_or("")
                .trim_end_matches(']');
            let mut item: Option<&mut toml_edit::Item> = Some(doc.as_item_mut());
            for part in split_section(section) {
                item = item.and_then(|i| i.get_mut(part.as_str()));
            }
            if let Some(table) = item.and_then(toml_edit::Item::as_table_like_mut)
                && table.remove(&finding.name).is_some()
            {
                removed += 1;
            }
        }
        crate::write::replace(&path, doc.to_string())?;
    }
    Ok(removed)
}

fn split_section(section: &str) -> Vec<String> {
    if let Some(rest) = section.strip_prefix("target.")
        && let Some(kind) = SECTIONS.iter().find(|s| rest.ends_with(&format!(".{s}")))
    {
        let target = rest.get(..rest.len() - kind.len() - 1).unwrap_or(rest);
        return vec!["target".to_owned(), target.to_owned(), (*kind).to_owned()];
    }
    vec![section.to_owned()]
}
