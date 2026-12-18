use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::LazyLock;

use serde::Deserialize;

use super::config::PluginSetting;

const DATA: &str = include_str!("../../../data/knip-plugins.json");
const BINARIES: &str = include_str!("../../../data/knip-global-binaries.json");

#[derive(Debug, Clone, Default, Deserialize)]
pub(crate) struct Plugin {
    #[serde(skip)]
    pub(crate) name: String,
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
