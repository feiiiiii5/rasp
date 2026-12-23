#![expect(
    clippy::excessive_nesting,
    reason = "AST, glob and graph walks mirror nested node shapes"
)]

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use anyhow::{Context as _, Result};

use super::super::report::{Issue, Kind};

#[derive(Debug, Clone)]
pub(crate) struct Removal {
    pub(crate) path: PathBuf,
    pub(crate) kind: Kind,
    pub(crate) range: (u32, u32),
}

#[derive(Debug, Default)]
pub(crate) struct Plan {
    pub(crate) files: Vec<PathBuf>,
    pub(crate) exports: Vec<Removal>,
    pub(crate) dependencies: Vec<(PathBuf, String, String)>,
    pub(crate) kept: Vec<&'static str>,
}

#[derive(Debug, Default)]
pub(crate) struct Applied {
    pub(crate) exports: usize,
    pub(crate) dependencies: usize,
    pub(crate) files: usize,
    pub(crate) kept: usize,
}

impl Plan {
    pub(crate) fn retain(&mut self, issues: &[Issue]) {
        let kinds: BTreeSet<Kind> = issues.iter().map(|i| i.kind).collect();
        if !kinds.contains(&Kind::Files) {
            self.files.clear();
        }
        self.exports.retain(|r| kinds.contains(&r.kind));
        let shown = |section: &str| {
            (section == "dependencies" && kinds.contains(&Kind::Dependencies))
                || (section == "devDependencies" && kinds.contains(&Kind::DevDependencies))
        };
        self.dependencies.retain(|(_, section, _)| shown(section));
        self.kept.retain(|section| shown(section));
    }

    pub(crate) fn apply(&self, types: &BTreeSet<String>, remove_files: bool) -> Result<Applied> {
        let wants = |key: &str| types.is_empty() || types.contains(key);
        let mut applied = Applied {
            kept: self.kept.iter().filter(|section| wants(section)).count(),
            ..Applied::default()
        };
        if wants("exports") || wants("types") {
            let mut by_file: BTreeMap<&PathBuf, Vec<(u32, u32)>> = BTreeMap::new();
            for removal in &self.exports {
                let key = match removal.kind {
                    Kind::Types | Kind::NsTypes => "types",
                    _ => "exports",
                };
                if wants(key) {
                    by_file
                        .entry(&removal.path)
                        .or_default()
                        .push(removal.range);
                }
            }
            let empty = regex::Regex::new(r"(?m)^\s*export\s+(type\s+)?\{\s*,?\s*\};?[ \t]*\n?")?;
            let dangling = regex::Regex::new(r"(export\s+(?:type\s+)?\{[^}]*?),(\s*)\}")?;
            for (path, mut ranges) in by_file {
                let source = std::fs::read_to_string(path)
                    .with_context(|| format!("cannot read {}", path.display()))?;
                ranges.sort_unstable();
                ranges.dedup();
                let mut out = source.clone();
                for (start, end) in ranges.into_iter().rev() {
                    let (start, mut end) = (start as usize, end as usize);
                    let tail = out.get(end..).unwrap_or("");
                    let is_specifier = out
                        .get(start..end)
                        .is_some_and(|s| !s.starts_with("export"));
                    if is_specifier {
                        let skip = tail.len() - tail.trim_start_matches([' ', '\t']).len();
                        if out.get(end + skip..).is_some_and(|t| t.starts_with(',')) {
                            end += skip + 1;
                            let rest = out.get(end..).unwrap_or("");
                            end += rest.len() - rest.trim_start_matches([' ', '\t', '\n']).len();
                        }
                    }
                    if let (Some(head), Some(rest)) = (out.get(..start), out.get(end..)) {
                        out = format!("{head}{rest}");
                        applied.exports += 1;
                    }
                }
                let out = empty.replace_all(&out, "").into_owned();
                let out = dangling.replace_all(&out, "$1$2}").into_owned();
                if out != source {
                    crate::write::replace(path, out)
                        .with_context(|| format!("cannot write {}", path.display()))?;
                }
            }
        }
        let wants_deps = wants("dependencies") || wants("devDependencies");
        if wants_deps {
            let mut by_file: BTreeMap<&PathBuf, Vec<(&str, &str)>> = BTreeMap::new();
            for (path, section, name) in &self.dependencies {
                if wants(section) {
                    by_file.entry(path).or_default().push((section, name));
                }
            }
            for (path, removals) in by_file {
                let source = crate::engine::read_text(path)
                    .with_context(|| format!("cannot read {}", path.display()))?;
                let mut value: serde_json::Value = serde_json::from_str(&source)?;
                for (section, name) in removals {
                    if let Some(map) = value
                        .get_mut(section)
                        .and_then(serde_json::Value::as_object_mut)
                        && map.shift_remove(name).is_some()
                    {
                        applied.dependencies += 1;
                    }
                }
                let indent = source
                    .lines()
                    .nth(1)
                    .map(|l| l.len() - l.trim_start().len())
                    .filter(|n| *n > 0)
                    .unwrap_or(2);
                let tabs = source.lines().nth(1).is_some_and(|l| l.starts_with('\t'));
                let indent_bytes = if tabs {
                    b"\t".to_vec()
                } else {
                    b" ".repeat(indent)
                };
                let mut buffer = Vec::new();
                let formatter = serde_json::ser::PrettyFormatter::with_indent(&indent_bytes);
                let mut serializer = serde_json::Serializer::with_formatter(&mut buffer, formatter);
                serde::Serialize::serialize(&value, &mut serializer)?;
                buffer.push(b'\n');
                crate::write::replace(path, buffer)
                    .with_context(|| format!("cannot write {}", path.display()))?;
            }
        }
        if remove_files && wants("files") {
            for file in &self.files {
                if std::fs::remove_file(file).is_ok() {
                    applied.files += 1;
                }
            }
        }
        Ok(applied)
    }
}
