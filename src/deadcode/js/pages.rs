use std::collections::HashSet;
use std::path::Path;
use std::sync::LazyLock;

use rayon::prelude::*;

const TEMPLATES: &[&str] = &["htm", "html", "inc", "latte", "php", "phtml", "tpl", "twig"];
const MANIFESTS: &[&str] = &["block.json", "extension.json", "skin.json"];

static SCRIPT_NAME: LazyLock<Option<regex::Regex>> =
    LazyLock::new(|| regex::Regex::new(r"[\w@./-]*[\w-]\.(?:[cm]?js|jsx|tsx?|vue)\b").ok());

#[derive(Debug, Default)]
pub(crate) struct Pages {
    names: HashSet<String>,
}

fn has_extension(path: &Path, extensions: &[&str]) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| extensions.contains(&ext))
}

pub(crate) fn served_by_php(dir: &Path) -> bool {
    dir.join("composer.json").is_file()
        || std::fs::read_dir(dir).is_ok_and(|entries| {
            entries
                .flatten()
                .any(|entry| has_extension(&entry.path(), &["php"]))
        })
}

fn script_names(path: &Path) -> Vec<String> {
    let text = std::fs::read(path).unwrap_or_default();
    let text = String::from_utf8_lossy(&text);
    SCRIPT_NAME
        .iter()
        .flat_map(|name| name.find_iter(&text))
        .flat_map(|found| {
            let name = found.as_str().trim_start_matches(['.', '/']);
            let source = name
                .strip_suffix(".min.js")
                .map(|source| format!("{source}.js"));
            [Some(name.to_owned()), source]
        })
        .flatten()
        .filter(|name| !name.starts_with("index."))
        .collect()
}

impl Pages {
    pub(crate) fn read(root: &Path) -> Self {
        let pages: Vec<_> = ignore::WalkBuilder::new(root)
            .hidden(false)
            .require_git(false)
            .filter_entry(|entry| {
                entry.file_name() != "node_modules" && entry.file_name() != ".git"
            })
            .build()
            .flatten()
            .map(ignore::DirEntry::into_path)
            .filter(|path| {
                has_extension(path, TEMPLATES)
                    || path
                        .file_name()
                        .is_some_and(|name| MANIFESTS.iter().any(|manifest| name == *manifest))
            })
            .collect();
        Self {
            names: pages
                .par_iter()
                .flat_map_iter(|path| script_names(path))
                .collect(),
        }
    }

    pub(crate) fn name(&self, script: &str) -> bool {
        self.names.contains(script)
            || script
                .match_indices('/')
                .filter_map(|(at, _)| script.get(at + 1..))
                .any(|rest| self.names.contains(rest))
    }
}
