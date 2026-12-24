use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use globset::{Glob, GlobSet, GlobSetBuilder};
use ruff_workspace::configuration::Configuration;
use ruff_workspace::pyproject::settings_toml;
use ruff_workspace::resolver::{
    ConfigurationOrigin, ConfigurationTransformer, resolve_scoped_settings,
};

use crate::config::{self, Config};
use crate::engine::{self, WalkEntry};

#[derive(Debug, Default)]
pub(crate) struct Excluded {
    pub(crate) globs: Vec<String>,
    pub(crate) unreadable: Vec<Unreadable>,
}

pub(crate) fn excluded(
    root: &Path,
    config: &Config,
    targets: &[PathBuf],
    nested_configs: bool,
) -> Result<Excluded> {
    let (mut excluded, kept) = listed(root, config, targets, nested_configs)?;
    if !config.files.vendored
        && (targets.is_empty() || targets.iter().any(|target| !target.is_file()))
    {
        excluded.globs.extend(vendored(root, targets, &kept));
    }
    Ok(excluded)
}

fn vendored(root: &Path, targets: &[PathBuf], kept: &[WalkEntry]) -> Vec<String> {
    let packages: HashSet<&str> = kept
        .iter()
        .filter(|entry| entry.is_dir && root != entry.path)
        .filter_map(|entry| entry.path.file_name()?.to_str())
        .filter(|name| engine::VENDORED.contains(name))
        .collect();
    let mut out: Vec<String> = engine::VENDORED
        .iter()
        .filter(|name| !packages.contains(*name))
        .map(|name| (*name).to_owned())
        .collect();
    if !packages.is_empty() {
        out.extend(
            engine::walk_with(&[root.to_path_buf()], targets, true, true, true)
                .iter()
                .filter(|entry| entry.is_dir && engine::is_vendored(&entry.path))
                .filter(|entry| !targets.iter().any(|target| target.starts_with(&entry.path)))
                .map(|entry| literal(&entry.path)),
        );
    }
    out
}

fn listed(
    root: &Path,
    config: &Config,
    targets: &[PathBuf],
    nested_configs: bool,
) -> Result<(Excluded, Vec<WalkEntry>)> {
    let dirs: HashSet<&Path> = root
        .ancestors()
        .chain(targets.iter().flat_map(|target| target.ancestors().skip(1)))
        .collect();
    let above = dirs.iter().any(|dir| dir.join(".raspignore").is_file());
    if config.files.exclude.is_empty() && !above && targets.iter().all(|target| target.is_file()) {
        let excluded = Excluded {
            globs: Vec::new(),
            unreadable: if nested_configs {
                unreadable_configs(&[], root, targets)
            } else {
                Vec::new()
            },
        };
        return Ok((excluded, Vec::new()));
    }
    let start = [root.to_path_buf()];
    let kept = engine::walk_with(&start, targets, true, true, config.files.vendored);
    let unreadable = if nested_configs {
        unreadable_configs(&kept, root, targets)
    } else {
        Vec::new()
    };
    let mut out: Vec<String> = unreadable
        .iter()
        .map(|config| literal(&config.dir))
        .collect();
    let raspignore = above
        || kept.iter().any(|entry| {
            entry
                .path
                .file_name()
                .is_some_and(|name| name == ".raspignore")
        });
    if config.files.exclude.is_empty() && !raspignore {
        let excluded = Excluded {
            globs: out,
            unreadable,
        };
        return Ok((excluded, kept));
    }
    let all = if raspignore {
        engine::walk_with(&start, targets, true, false, config.files.vendored)
    } else {
        Vec::new()
    };
    let tree = if raspignore { &all } else { &kept };
    let base = globset::escape(&dunce::simplified(root).to_string_lossy());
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
        let paths: HashSet<&Path> = kept.iter().map(|entry| entry.path.as_path()).collect();
        out.extend(dropped(root, &all, &paths).iter().map(|path| literal(path)));
    }
    let excluded = Excluded {
        globs: out,
        unreadable,
    };
    Ok((excluded, kept))
}

#[derive(Debug, Clone)]
pub(crate) struct Unreadable {
    dir: PathBuf,
    config: PathBuf,
    reason: String,
    pub(crate) holds_python: bool,
}

impl Unreadable {
    pub(crate) fn covers(&self, path: &Path) -> bool {
        path.starts_with(&self.dir)
    }

    pub(crate) fn message(&self, root: &Path, undone: &str) -> String {
        format!(
            "the Python files under {} were not {undone}, because ruff cannot read {}: {}",
            engine::relative(root, &self.dir),
            engine::relative(root, &self.config),
            self.reason.lines().next().unwrap_or_default(),
        )
    }
}

struct Plain;

impl ConfigurationTransformer for Plain {
    fn transform(&self, config: Configuration) -> Configuration {
        config
    }
}

fn configured_dir<'a>(root: &Path, target: &'a Path) -> Option<&'a Path> {
    if !target.starts_with(root) || (target.is_file() && !crate::python::is_python(target)) {
        return None;
    }
    target
        .ancestors()
        .skip(usize::from(target.is_file()))
        .take_while(|dir| *dir != root)
        .find(|dir| !matches!(settings_toml(dir), Ok(None)))
}

fn unreadable_configs(entries: &[WalkEntry], root: &Path, targets: &[PathBuf]) -> Vec<Unreadable> {
    let configs: HashSet<&Path> = entries
        .iter()
        .filter(|entry| {
            entry.path.file_name().is_some_and(|name| {
                name == "pyproject.toml" || name == "ruff.toml" || name == ".ruff.toml"
            })
        })
        .filter_map(|entry| entry.path.parent())
        .filter(|dir| *dir != root)
        .chain(
            targets
                .iter()
                .filter_map(|target| configured_dir(root, target)),
        )
        .collect();
    let mut found: Vec<Unreadable> = configs
        .into_iter()
        .filter_map(|dir| {
            let error = match settings_toml(dir) {
                Ok(None) => return None,
                Ok(Some(config)) => {
                    resolve_scoped_settings(&config, &Plain, ConfigurationOrigin::Ancestor, None)
                        .err()?
                }
                Err(error) => error,
            };
            Some(Unreadable {
                holds_python: entries
                    .iter()
                    .map(|entry| &entry.path)
                    .chain(targets)
                    .any(|path| path.starts_with(dir) && crate::python::is_python(path)),
                dir: dir.to_path_buf(),
                config: ["ruff.toml", ".ruff.toml"]
                    .iter()
                    .map(|name| dir.join(name))
                    .find(|path| path.is_file())
                    .unwrap_or_else(|| dir.join("pyproject.toml")),
                reason: error.chain().last().map_or_default(ToString::to_string),
            })
        })
        .collect();
    found.sort_by(|a, b| a.config.cmp(&b.config));
    found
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
