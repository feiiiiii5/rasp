use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use serde::Deserialize;
use serde_json::Value as Json;

use super::config::PluginSetting;

const DATA: &str = include_str!("../../../data/knip-plugins.json");
const BINARIES: &str = include_str!("../../../data/knip-global-binaries.json");

#[derive(Debug, Clone, Default, Deserialize)]
pub(crate) struct Plugin {
    #[serde(skip)]
    pub(crate) name: String,
    #[serde(skip)]
    pub(crate) files: Vec<PathBuf>,
    #[serde(default)]
    enablers: Vec<String>,
    #[serde(default)]
    custom: bool,
    #[serde(default)]
    pub(crate) config: Vec<String>,
    #[serde(default)]
    pub(crate) entry: Vec<String>,
    #[serde(default)]
    pub(crate) production: Vec<String>,
    #[serde(default)]
    pub(crate) project: Vec<String>,
    #[serde(default)]
    pub(crate) alias: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    pub(crate) dependencies: Vec<String>,
    #[serde(default, rename = "ignoreDependencies")]
    pub(crate) ignore_dependencies: Vec<String>,
    #[serde(default, rename = "ignoreUnresolved")]
    pub(crate) ignore_unresolved: Vec<String>,
}

impl Plugin {
    pub(crate) fn move_sources(&mut self, dir: &Path, settings: &[Json]) {
        let setting = |pointers: &[&str]| {
            settings.iter().find_map(|value| {
                pointers
                    .iter()
                    .find_map(|pointer| value.pointer(pointer).and_then(Json::as_str))
                    .map(|text| {
                        text.trim_start_matches("./")
                            .trim_end_matches('/')
                            .to_owned()
                    })
            })
        };
        let Some(known) = PLUGINS.iter().find(|plugin| plugin.name == self.name) else {
            return;
        };
        match self.name.as_str() {
            "astro" => {
                if let Some(source) = setting(&["/srcDir"]) {
                    let shift = |pattern: &mut String| {
                        if !known.entry.contains(pattern) && !known.production.contains(pattern) {
                            return;
                        }
                        let (sign, body) = pattern
                            .strip_prefix('!')
                            .map_or(("", pattern.as_str()), |rest| ("!", rest));
                        if let Some(rest) = body.strip_prefix("src/") {
                            *pattern = format!("{sign}{source}/{rest}");
                        }
                    };
                    self.entry.iter_mut().for_each(shift);
                    self.production.iter_mut().for_each(shift);
                }
            }
            "nuxt" => {
                let source = setting(&["/srcDir"])
                    .or_else(|| dir.join("app").is_dir().then(|| "app".to_owned()))
                    .filter(|source| !source.is_empty());
                self.production.clone_from(&known.production);
                if let Some(source) = source {
                    let moved = known
                        .production
                        .iter()
                        .chain(&known.entry)
                        .filter(|p| !p.starts_with("server/") && !p.starts_with("shared/"))
                        .map(|p| format!("{source}/{p}"));
                    self.production.extend(moved);
                    for key in ["~/*", "@/*"] {
                        drop(
                            self.alias.insert(
                                key.to_owned(),
                                vec![format!("{source}/*"), "*".to_owned()],
                            ),
                        );
                    }
                }
            }
            "sveltekit" => {
                if let Some(lib) = setting(&["/kit/files/lib", "/files/lib"]) {
                    drop(self.alias.insert("$lib".to_owned(), vec![lib.clone()]));
                    drop(
                        self.alias
                            .insert("$lib/*".to_owned(), vec![format!("{lib}/*")]),
                    );
                }
            }
            _ => {}
        }
    }
}

static PLUGINS: LazyLock<Vec<Plugin>> = LazyLock::new(|| {
    let map: BTreeMap<String, Plugin> = serde_json::from_str(DATA).unwrap_or_default();
    map.into_iter()
        .map(|(name, mut plugin)| {
            plugin.name = name;
            plugin
        })
        .collect()
});

pub(crate) static GLOBAL_BINARIES: LazyLock<BTreeSet<String>> =
    LazyLock::new(|| serde_json::from_str(BINARIES).unwrap_or_default());

pub(crate) fn count() -> usize {
    PLUGINS.len()
}

fn enabled_by(enabler: &str, deps: &BTreeSet<String>) -> bool {
    if let Some(body) = enabler.strip_prefix('/').and_then(|e| e.strip_suffix('/')) {
        let Ok(regex) = regex::Regex::new(body) else {
            return false;
        };
        deps.iter().any(|d| regex.is_match(d))
    } else {
        deps.contains(enabler)
    }
}

fn custom_enabled(
    name: &str,
    ws_dir: &Path,
    root_dir: &Path,
    deps: &BTreeSet<String>,
    is_root: bool,
) -> bool {
    let has = |file: &str| ws_dir.join(file).exists() || root_dir.join(file).exists();
    match name {
        "bun" => {
            has("bun.lock")
                || has("bun.lockb")
                || deps.contains("bun-types")
                || deps.contains("@types/bun")
        }
        "github-actions" => is_root && root_dir.join(".github/workflows").is_dir(),
        "node" => true,
        "tsx" => deps.contains("tsx"),
        "dotenv" => deps.contains("dotenv") || deps.contains("dotenv-cli"),
        "pnpm" => has("pnpm-lock.yaml") || has("pnpm-workspace.yaml"),
        "yarn" => has("yarn.lock"),
        "rails" => {
            ws_dir.join("config/application.rb").exists() || ws_dir.join("bin/rails").exists()
        }
        "rails-importmap" => ws_dir.join("config/importmap.rb").exists(),
        "mise" => is_root && (has("mise.toml") || has(".mise.toml")),
        "travis" => is_root && has(".travis.yml"),
        "taskfile" => has("Taskfile.yml") || has("taskfile.yml"),
        "env-cmd"
        | "c8"
        | "glob"
        | "retry-cli"
        | "start-server-and-test"
        | "ts-node-dev"
        | "vite-node"
        | "oxc-node"
        | "firebase" => deps.contains(name),
        _ => false,
    }
}

pub(crate) fn pinned_names(ws_dir: &Path) -> Vec<String> {
    static NAME: LazyLock<Option<regex::Regex>> = LazyLock::new(|| {
        regex::Regex::new(
            r#"(?m)^\s*pin\s*\(?\s*["']([^"']+)|^\s*pin_all_from\b.*\bunder:\s*["']([^"']+)"#,
        )
        .ok()
    });
    let text = crate::engine::read_text(ws_dir.join("config/importmap.rb")).unwrap_or_default();
    NAME.iter()
        .flat_map(|name| name.captures_iter(&text))
        .filter_map(|found| found.get(1).or_else(|| found.get(2)))
        .filter_map(|name| super::package_name(name.as_str()))
        .collect()
}

pub(crate) fn enabled(
    deps: &BTreeSet<String>,
    settings: &BTreeMap<String, PluginSetting>,
    ws_dir: &Path,
    root_dir: &Path,
    is_root: bool,
) -> Vec<Plugin> {
    let mut out = Vec::new();
    for plugin in PLUGINS.iter() {
        let setting = settings.get(&plugin.name).cloned().unwrap_or_default();
        let on = match &setting {
            PluginSetting::Off => false,
            PluginSetting::Custom { .. } => true,
            PluginSetting::Auto => {
                if plugin.custom {
                    custom_enabled(&plugin.name, ws_dir, root_dir, deps, is_root)
                } else {
                    plugin.enablers.iter().any(|e| enabled_by(e, deps))
                }
            }
        };
        if !on {
            continue;
        }
        let mut plugin = plugin.clone();
        if let PluginSetting::Custom {
            config,
            entry,
            project,
        } = setting
        {
            if let Some(config) = config {
                plugin.config = config;
            }
            if let Some(entry) = entry {
                plugin.entry = entry;
                plugin.production.clear();
            }
            if let Some(project) = project {
                plugin.project = project;
            }
        }
        out.push(plugin);
    }
    out
}
