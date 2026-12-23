use std::path::{Path, PathBuf};

use serde_json::Value as Json;

use super::super::glob::Patterns;
use super::{DEFAULT_EXTENSIONS, is_script, source_stems, value_strings};

fn deep(target: &str) -> String {
    let target = target.strip_prefix("./").unwrap_or(target);
    format!("/{target}")
        .replacen("/*", "/**/*", 1)
        .trim_start_matches('/')
        .to_owned()
}

#[derive(Debug, Default)]
pub(super) struct Layout {
    out: Option<String>,
    source: Option<String>,
}

impl Layout {
    pub(super) fn read(dir: &Path) -> Self {
        let (out, source) = super::tsconfig::folders(dir).unzip();
        Self {
            out,
            source: source.flatten(),
        }
    }

    pub(super) fn source_of(&self, target: &str) -> Option<String> {
        let source = self.source.as_deref()?;
        let rest = self.compiled(target)?;
        Some(
            format!("{source}/{rest}")
                .trim_start_matches('/')
                .to_owned(),
        )
    }

    fn compiled<'t>(&self, target: &'t str) -> Option<&'t str> {
        target
            .trim_start_matches("./")
            .strip_prefix(self.out.as_deref()?)?
            .strip_prefix('/')
    }
}

fn sources(target: &str, layout: &Layout) -> Vec<String> {
    let target = deep(target);
    let bare = target.ends_with("/*");
    let moved = layout.source_of(&target);
    let compiled = layout.compiled(&target).is_some();
    let stems: Vec<String> = moved
        .iter()
        .flat_map(|moved| source_stems(moved).into_iter().take(1))
        .chain(
            source_stems(&target)
                .into_iter()
                .filter(|stem| compiled || !stem.starts_with("**")),
        )
        .map(|stem| {
            if bare {
                stem
            } else {
                format!("{stem}.{DEFAULT_EXTENSIONS}")
            }
        })
        .collect();
    std::iter::once(target).chain(stems).collect()
}

pub(super) fn wildcard_entries(
    files: &[(PathBuf, String)],
    target: &str,
    hidden: &[String],
    layout: &Layout,
) -> Vec<PathBuf> {
    if target.trim_start_matches("./") == "*" {
        return Vec::new();
    }
    let matching = |pattern: &String| -> Vec<&(PathBuf, String)> {
        let set = Patterns::new(std::slice::from_ref(pattern));
        files
            .iter()
            .filter(|(path, rel)| is_script(path) && set.matches(rel))
            .collect()
    };
    let Some((at, found)) = sources(target, layout)
        .iter()
        .map(matching)
        .enumerate()
        .find(|(_, found)| !found.is_empty())
    else {
        return Vec::new();
    };
    let hidden: Vec<String> = hidden
        .iter()
        .filter_map(|target| sources(target, layout).into_iter().nth(at))
        .collect();
    let hidden = Patterns::new(&hidden);
    found
        .into_iter()
        .filter(|(_, rel)| !hidden.matches(rel))
        .map(|(path, _)| path.clone())
        .collect()
}

pub(super) fn hidden_targets(manifest: &Json, target: &str) -> Vec<String> {
    let Some(exports) = manifest.get("exports").and_then(Json::as_object) else {
        return Vec::new();
    };
    let nulls = || {
        exports
            .iter()
            .filter(|(subpath, target)| target.is_null() && subpath.starts_with("./"))
    };
    let names_target = |value: &Json| {
        let mut targets = Vec::new();
        value_strings(value, &mut targets);
        targets.iter().any(|value| value == target)
    };
    exports
        .iter()
        .filter(|(key, value)| key.starts_with("./") && names_target(value))
        .map(|(key, _)| {
            nulls()
                .filter_map(|(subpath, _)| captured(subpath, key))
                .map(|part| target.replace('*', &part))
                .collect::<Vec<_>>()
        })
        .reduce(|mut hidden, other| {
            hidden.retain(|target| other.contains(target));
            hidden
        })
        .unwrap_or_default()
}

fn captured(subpath: &str, key: &str) -> Option<String> {
    let (prefix, suffix) = key.split_once('*')?;
    let Some((head, tail)) = subpath.split_once('*') else {
        return subpath
            .strip_prefix(prefix)?
            .strip_suffix(suffix)
            .filter(|part| !part.is_empty())
            .map(str::to_owned);
    };
    let part = head.strip_prefix(prefix)?;
    if part.is_empty() && subpath.len() <= key.len() {
        return None;
    }
    tail.strip_suffix(suffix).map_or_else(
        || suffix.ends_with(tail).then(|| format!("{part}*")),
        |rest| Some(format!("{part}*{rest}")),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(names: &[&str], target: &str, hidden: &[&str], out: Option<&str>) -> Vec<String> {
        let layout = Layout {
            out: out.map(str::to_owned),
            source: None,
        };
        let files: Vec<_> = names
            .iter()
            .map(|name| (PathBuf::from(name), (*name).to_owned()))
            .collect();
        let hidden: Vec<String> = hidden.iter().map(|&name| name.to_owned()).collect();
        wildcard_entries(&files, target, &hidden, &layout)
            .iter()
            .map(|path| path.to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn a_published_folder_without_sources_does_not_name_the_whole_project() {
        let files = ["scripts/a.ts", "tools/b.ts"];
        assert!(found(&files, "./dist/*", &[], None).is_empty(), "no source");
        assert_eq!(found(&files, "./dist/*.js", &[], Some("dist")), files);
        assert_eq!(
            found(&["src/a.ts", "b.ts"], "./dist/*.js", &[], Some("dist")),
            ["src/a.ts"]
        );
    }

    #[test]
    fn null_targets_hide_files() {
        let manifest = serde_json::json!({"exports": {
            "./*": {"import": "./dist/*.js"},
            "./internal/*": null,
            "./internal/open/*": "./dist/internal/open/*.js",
            "./secret": null,
        }});
        let hidden = hidden_targets(&manifest, "./dist/*.js");
        assert_eq!(hidden, ["./dist/internal/*.js", "./dist/secret.js"]);
        let open = hidden_targets(&manifest, "./dist/internal/open/*.js");
        assert!(open.is_empty(), "{open:?}");
        let hidden: Vec<&str> = hidden.iter().map(String::as_str).collect();
        let files = ["src/a.ts", "src/internal/b.ts", "src/secret.ts"];
        assert_eq!(found(&files, "./dist/*.js", &hidden, None), ["src/a.ts"]);
    }
}
