use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::UNIX_EPOCH;

use twox_hash::XxHash3_128;

use super::managed::Tool;

pub(crate) struct Key {
    parts: Vec<String>,
    candidates: BTreeSet<PathBuf>,
}

impl Key {
    pub(crate) fn new(settings: String) -> Self {
        Self {
            parts: vec![settings],
            candidates: BTreeSet::new(),
        }
    }

    pub(crate) fn part(&mut self, part: Option<String>) -> Option<()> {
        self.parts.push(part?);
        Some(())
    }

    pub(crate) fn tool(&mut self, tool: &Tool) -> Option<()> {
        let path = std::env::var_os(tool.env)
            .map(PathBuf::from)
            .or_else(|| tool.installed_path().ok())?;
        self.part(stamp(&path))
    }

    pub(crate) fn binary(&mut self, path: &Path) -> Option<()> {
        self.part(stamp(path))
    }

    pub(crate) fn probe(&mut self, binary: &Path, args: &[&str], dir: &Path) -> Option<()> {
        let output = Command::new(binary)
            .args(args)
            .current_dir(dir)
            .stdin(Stdio::null())
            .output()
            .ok()
            .filter(|output| output.status.success())?;
        self.parts.push(format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        ));
        Some(())
    }

    pub(crate) fn ancestors(&mut self, files: &[PathBuf], names: &[&str]) -> Option<()> {
        let mut dirs = BTreeSet::new();
        for file in files {
            let absolute = std::path::absolute(file).ok()?;
            let Some(parent) = absolute.parent() else {
                continue;
            };
            if !dirs.insert(parent.to_path_buf()) {
                continue;
            }
            for dir in parent.ancestors() {
                self.candidates
                    .extend(names.iter().map(|name| dir.join(name)));
            }
        }
        Some(())
    }

    pub(crate) fn home(&mut self, names: &[&str]) {
        if let Some(home) = std::env::home_dir() {
            self.candidates
                .extend(names.iter().map(|name| home.join(name)));
        }
        if let Some(config) = std::env::var_os("XDG_CONFIG_HOME") {
            self.candidates.extend(
                names
                    .iter()
                    .filter_map(|name| name.strip_prefix(".config/"))
                    .map(|name| PathBuf::from(&config).join(name)),
            );
        }
    }

    pub(crate) fn file(&mut self, path: PathBuf) {
        _ = self.candidates.insert(path);
    }

    pub(crate) fn files(&mut self, paths: impl IntoIterator<Item = PathBuf>) {
        self.candidates.extend(paths);
    }

    pub(crate) fn follow_yaml(&mut self, keys: &[&str]) -> Option<()> {
        let mut queue: Vec<PathBuf> = self.candidates.iter().cloned().collect();
        while let Some(path) = queue.pop() {
            let is_yaml = path
                .extension()
                .is_some_and(|ext| ext == "yml" || ext == "yaml");
            let Some(text) = is_yaml
                .then(|| std::fs::read_to_string(&path).ok())
                .flatten()
            else {
                continue;
            };
            let Ok(serde_yaml_ng::Value::Mapping(map)) = serde_yaml_ng::from_str(&text) else {
                continue;
            };
            let dir = path.parent().unwrap_or_else(|| Path::new("."));
            for key in keys {
                let references = match map.get(*key) {
                    Some(serde_yaml_ng::Value::String(one)) => vec![one.clone()],
                    Some(serde_yaml_ng::Value::Sequence(many)) => many
                        .iter()
                        .filter_map(|item| item.as_str().map(str::to_owned))
                        .collect(),
                    _ => Vec::new(),
                };
                for reference in references {
                    if reference.contains("://") {
                        return None;
                    }
                    if reference.starts_with("package:") {
                        continue;
                    }
                    let target = dir.join(&reference);
                    if self.candidates.insert(target.clone()) {
                        queue.push(target);
                    }
                }
            }
        }
        Some(())
    }

    pub(crate) fn env(&mut self, prefixes: &[&str]) {
        let mut env: Vec<String> = std::env::vars()
            .filter(|(key, _)| prefixes.iter().any(|prefix| key.starts_with(prefix)))
            .map(|(key, value)| format!("{key}={value}"))
            .collect();
        env.sort();
        self.parts.extend(env);
    }

    pub(crate) fn finish(
        mut self,
        name: &str,
        reject: impl Fn(&Path, &[u8]) -> bool,
    ) -> Option<u128> {
        for candidate in std::mem::take(&mut self.candidates) {
            if let Ok(bytes) = std::fs::read(&candidate) {
                if reject(&candidate, &bytes) {
                    return None;
                }
                self.parts.push(format!(
                    "{}={:x}",
                    candidate.display(),
                    XxHash3_128::oneshot(&bytes)
                ));
            }
        }
        let parts: Vec<&str> = self.parts.iter().map(String::as_str).collect();
        Some(crate::cache::namespace(name, &parts))
    }
}

pub(crate) fn stamp(path: &Path) -> Option<String> {
    let path = std::fs::canonicalize(path).ok()?;
    let meta = std::fs::metadata(&path).ok()?;
    let modified = meta
        .modified()
        .ok()?
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_nanos();
    Some(format!("{}:{}:{modified}", path.display(), meta.len()))
}
