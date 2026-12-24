use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde_json::Value as Json;

use super::super::glob::{Patterns, absolute};

#[derive(Debug, Default, Clone)]
struct Options {
    include: Option<Vec<String>>,
    exclude: Option<Vec<String>>,
    files: Option<Vec<String>>,
    out: Option<String>,
    source: Option<String>,
}

fn read(path: &Path) -> Option<Json> {
    json5::from_str(&crate::engine::read_text(path).ok()?).ok()
}

fn extended(dir: &Path, specifier: &str) -> Option<PathBuf> {
    let found = |path: PathBuf| {
        [
            path.clone(),
            PathBuf::from(format!("{}.json", path.display())),
            path.join("tsconfig.json"),
        ]
        .into_iter()
        .find(|candidate| candidate.is_file())
    };
    if specifier.starts_with('.') || Path::new(specifier).is_absolute() {
        return found(dir.join(specifier));
    }
    dir.ancestors()
        .find_map(|parent| found(parent.join("node_modules").join(specifier)))
}

fn load(path: &Path, seen: &mut HashSet<PathBuf>) -> Options {
    let mut options = Options::default();
    let path = dunce::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let (Some(value), Some(dir), true) = (read(&path), path.parent(), seen.insert(path.clone()))
    else {
        return options;
    };
    let parents = match value.get("extends") {
        Some(Json::String(one)) => vec![one.as_str()],
        Some(Json::Array(many)) => many.iter().filter_map(Json::as_str).collect(),
        _ => Vec::new(),
    };
    for parent in parents {
        if let Some(parent) = extended(dir, parent) {
            let inherited = load(&parent, seen);
            options.include = inherited.include.or(options.include);
            options.exclude = inherited.exclude.or(options.exclude);
            options.files = inherited.files.or(options.files);
            options.out = inherited.out.or(options.out);
            options.source = inherited.source.or(options.source);
        }
    }
    let list = |key: &str| {
        value.get(key).and_then(Json::as_array).map(|items| {
            items
                .iter()
                .filter_map(Json::as_str)
                .map(|item| absolute(dir, item))
                .collect::<Vec<_>>()
        })
    };
    options.include = list("include").or(options.include);
    options.exclude = list("exclude").or(options.exclude);
    options.files = list("files").or(options.files);
    let folder = |pointer: &str| {
        let folder = value.pointer(pointer).and_then(Json::as_str)?;
        Some(absolute(dir, folder))
    };
    options.out = folder("/compilerOptions/outDir").or(options.out);
    options.source = folder("/compilerOptions/rootDir").or(options.source);
    options
}

pub(crate) fn included(root: &Path, dir: &Path) -> Option<Patterns> {
    let path = dir.join("tsconfig.json");
    if !path.is_file() {
        return None;
    }
    let options = load(&path, &mut HashSet::new());
    let mut set = Patterns::default();
    let mut add = |sign: &str, path: &str| {
        let rel = super::rel_path(root, Path::new(path));
        let name = rel.rsplit('/').next().unwrap_or(&rel);
        if name.contains(['*', '?', '.']) {
            set.add(&format!("{sign}{rel}"));
        } else {
            let rel = if rel.is_empty() {
                rel
            } else {
                format!("{rel}/")
            };
            set.add(&format!("{sign}{rel}**/*"));
        }
    };
    options.files.iter().flatten().for_each(|p| add("", p));
    if options.include.is_none() && options.files.is_none() {
        add("", &format!("{}/**/*", dir.display()));
    }
    options.include.iter().flatten().for_each(|p| add("", p));
    options.exclude.iter().flatten().for_each(|p| add("!", p));
    options
        .out
        .iter()
        .filter(|p| Path::new(p) != dir)
        .for_each(|p| add("!", p));
    Some(set)
}

pub(crate) fn folders(dir: &Path) -> Option<(String, Option<String>)> {
    let options = load(&dir.join("tsconfig.json"), &mut HashSet::new());
    let rel = |path: String| {
        let path = match path.split_once("${configDir}") {
            Some((_, rest)) => absolute(dir, rest.trim_start_matches(['/', '\\'])),
            None => path,
        };
        super::rel_path(dir, Path::new(&path))
    };
    let out = rel(options.out?);
    let inside = !out.is_empty() && !Path::new(&out).is_absolute();
    inside.then(|| {
        let source = options.source.map(rel);
        (out, source.filter(|path| !Path::new(path).is_absolute()))
    })
}
