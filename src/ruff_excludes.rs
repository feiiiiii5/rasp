use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use globset::{Glob, GlobSet, GlobSetBuilder};

use crate::config::{self, Config};
use crate::engine::{self, WalkEntry};

pub(crate) fn globs(root: &Path, config: &Config, targets: &[PathBuf]) -> Result<Vec<String>> {
    let mut out = listed(root, config, targets)?;
    if !config.files.vendored
        && (targets.is_empty() || targets.iter().any(|target| !target.is_file()))
    {
        out.extend(engine::VENDORED.iter().map(|name| (*name).to_owned()));
    }
    Ok(out)
}

fn listed(root: &Path, config: &Config, targets: &[PathBuf]) -> Result<Vec<String>> {
    let dirs: HashSet<&Path> = root
        .ancestors()
        .chain(targets.iter().flat_map(|target| target.ancestors().skip(1)))
        .collect();
    let above = dirs.iter().any(|dir| dir.join(".raspignore").is_file());
    if config.files.exclude.is_empty() && !above && targets.iter().all(|target| target.is_file()) {
        return Ok(Vec::new());
    }
    let start = [root.to_path_buf()];
    let kept = engine::walk_with(&start, targets, true, true, config.files.vendored);
    let raspignore = above
        || kept.iter().any(|entry| {
            entry
                .path
                .file_name()
                .is_some_and(|name| name == ".raspignore")
        });
    if config.files.exclude.is_empty() && !raspignore {
        return Ok(Vec::new());
    }
    let all = if raspignore {
        engine::walk_with(&start, targets, true, false, config.files.vendored)
    } else {
        Vec::new()
    };
    let tree = if raspignore { &all } else { &kept };
    let base = globset::escape(&dunce::simplified(root).to_string_lossy());
    let mut out = Vec::new();
    for pattern in &config.files.exclude {
        let globs = config::exclude_globs(pattern);
        if passable(&globs, root, tree)? {
            out.extend(globs.iter().map(|glob| format!("{base}/{glob}")));
        } else {
            let matcher = config::globset(std::slice::from_ref(pattern))?;
            out.extend(
                tree.iter()
                    .filter(|entry| !entry.is_dir && relevant(&entry.path))
                    .filter(|entry| matcher.is_match(engine::relative(root, &entry.path)))
                    .map(|entry| literal(&entry.path)),
            );
        }
    }
    if raspignore {
        let kept: HashSet<&Path> = kept.iter().map(|entry| entry.path.as_path()).collect();
        out.extend(dropped(root, &all, &kept).iter().map(|path| literal(path)));
    }
    Ok(out)
}

fn literal(path: &Path) -> String {
    globset::escape(&dunce::simplified(path).to_string_lossy())
}

fn relevant(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|name| name == "pyproject.toml")
        || path
            .extension()
            .is_some_and(|ext| matches!(ext.to_str(), Some("py" | "pyi" | "pyw" | "ipynb" | "md")))
}

fn passable(globs: &[String], root: &Path, tree: &[WalkEntry]) -> Result<bool> {
    let Some(first) = globs.first() else {
        return Ok(true);
    };
    if first
        .split('/')
        .any(|segment| segment.is_empty() || segment == "." || segment == "..")
    {
        return Ok(false);
    }
    if first.ends_with('*') || globs.len() > 1 {
        return Ok(true);
    }
    let matcher = single(first)?;
    Ok(!tree
        .iter()
        .any(|entry| entry.is_dir && matcher.is_match(engine::relative(root, &entry.path))))
}

fn single(glob: &str) -> Result<GlobSet> {
    let mut builder = GlobSetBuilder::new();
    _ = builder.add(Glob::new(glob).with_context(|| format!("bad glob `{glob}`"))?);
    Ok(builder.build()?)
}

fn dropped(root: &Path, all: &[WalkEntry], kept: &HashSet<&Path>) -> Vec<PathBuf> {
    let mut kept_below: HashMap<&Path, usize> = HashMap::new();
    let mut dropped_below: HashMap<&Path, usize> = HashMap::new();
    let files: Vec<&Path> = all
        .iter()
        .filter(|entry| !entry.is_dir && relevant(&entry.path))
        .map(|entry| entry.path.as_path())
        .collect();
    for file in &files {
        let counts = if kept.contains(file) {
            &mut kept_below
        } else {
            &mut dropped_below
        };
        for dir in file.ancestors().skip(1).take_while(|dir| *dir != root) {
            *counts.entry(dir).or_default() += 1;
        }
    }
    let gone = |dir: &Path| dropped_below.contains_key(dir) && !kept_below.contains_key(dir);
    let mut out: Vec<PathBuf> = files
        .iter()
        .filter(|file| !kept.contains(*file))
        .map(|file| {
            file.ancestors()
                .skip(1)
                .take_while(|dir| gone(dir))
                .last()
                .unwrap_or(file)
                .to_path_buf()
        })
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}
