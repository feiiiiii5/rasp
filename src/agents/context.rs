use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;

use anyhow::Result;
use serde::Serialize;

use crate::config::{self, Config, Preset};
use crate::engine::{self, DEFAULT_EXCLUDES, VENDORED};
use crate::lang::Lang;

const PACKAGE_MARKERS: &[(&str, &str)] = &[
    ("pnpm-lock.yaml", "pnpm"),
    ("yarn.lock", "yarn"),
    ("bun.lock", "bun"),
    ("bun.lockb", "bun"),
    ("package-lock.json", "npm"),
    ("Cargo.toml", "cargo"),
    ("go.mod", "go"),
    ("uv.lock", "uv"),
    ("poetry.lock", "poetry"),
    ("Pipfile", "pipenv"),
    ("requirements.txt", "pip"),
    ("pyproject.toml", "pyproject"),
    ("Gemfile", "bundler"),
    ("composer.json", "composer"),
    ("pom.xml", "maven"),
    ("build.gradle", "gradle"),
    ("build.gradle.kts", "gradle"),
    ("Package.swift", "swiftpm"),
    ("flake.nix", "nix"),
];

const MONOREPO_MARKERS: &[&str] = &[
    "pnpm-workspace.yaml",
    "turbo.json",
    "nx.json",
    "lerna.json",
    "rush.json",
    "go.work",
];

const MAX_LANGUAGES: usize = 12;
const MAX_DIRS: usize = 40;

#[derive(Debug, Serialize)]
pub(crate) struct LanguageCount {
    pub(crate) language: Lang,
    pub(crate) files: usize,
}

#[derive(Debug, Serialize)]
pub(crate) struct ConfigSummary {
    pub(crate) file: Option<String>,
    pub(crate) preset: &'static str,
    pub(crate) rules_configured: usize,
    pub(crate) overrides: usize,
    pub(crate) custom_rules: Vec<String>,
    pub(crate) excludes: Vec<String>,
    pub(crate) autofix: bool,
}

#[derive(Debug, Serialize)]
pub(crate) struct Context {
    pub(crate) files: usize,
    pub(crate) languages: Vec<LanguageCount>,
    pub(crate) package_managers: Vec<&'static str>,
    pub(crate) monorepo: Vec<String>,
    pub(crate) config: ConfigSummary,
    pub(crate) top_level_dirs: Vec<String>,
}

pub(crate) fn gather(root: &Path, config: &Config) -> Result<Context> {
    let files = engine::collect_files(root, &[], config)?;
    let mut counts: BTreeMap<Lang, usize> = BTreeMap::new();
    for path in &files {
        let lang = Lang::detect(&engine::relative(root, path));
        if lang != Lang::Text {
            *counts.entry(lang).or_default() += 1;
        }
    }
    let mut languages: Vec<LanguageCount> = counts
        .into_iter()
        .map(|(language, files)| LanguageCount { language, files })
        .collect();
    languages.sort_by(|a, b| b.files.cmp(&a.files).then(a.language.cmp(&b.language)));
    languages.truncate(MAX_LANGUAGES);
    let mut package_managers: Vec<&'static str> = PACKAGE_MARKERS
        .iter()
        .filter(|(file, _)| root.join(file).is_file())
        .map(|(_, name)| *name)
        .collect();
    package_managers.dedup();
    Ok(Context {
        files: files.len(),
        languages,
        package_managers,
        monorepo: monorepo_markers(root),
        config: summarize(root, config),
        top_level_dirs: top_level_dirs(root),
    })
}

fn monorepo_markers(root: &Path) -> Vec<String> {
    let mut found: Vec<String> = MONOREPO_MARKERS
        .iter()
        .filter(|name| root.join(name).is_file())
        .map(|name| (*name).to_owned())
        .collect();
    if engine::read_text(root.join("package.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .is_some_and(|value| value.get("workspaces").is_some())
    {
        found.push("package.json workspaces".to_owned());
    }
    if engine::read_text(root.join("Cargo.toml"))
        .ok()
        .and_then(|text| text.parse::<toml::Table>().ok())
        .is_some_and(|table| table.contains_key("workspace"))
    {
        found.push("Cargo.toml [workspace]".to_owned());
    }
    found
}

fn summarize(root: &Path, config: &Config) -> ConfigSummary {
    ConfigSummary {
        file: config::FILE_NAMES
            .iter()
            .find(|name| root.join(name).is_file())
            .map(|name| (*name).to_owned()),
        preset: match config.preset {
            Preset::Recommended => "recommended",
            Preset::Strict => "strict",
            Preset::None => "none",
        },
        rules_configured: config.rules.len(),
        overrides: config.overrides.len(),
        custom_rules: config.custom.iter().map(|c| c.id.clone()).collect(),
        excludes: config.files.exclude.clone(),
        autofix: config.agents.autofix,
    }
}

fn top_level_dirs(root: &Path) -> Vec<String> {
    let mut dirs: Vec<String> = std::fs::read_dir(root).map_or_default(|entries| {
        entries
            .filter_map(Result::ok)
            .filter(|entry| entry.file_type().is_ok_and(|t| t.is_dir()))
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| {
                !name.starts_with('.')
                    && !DEFAULT_EXCLUDES.contains(&name.as_str())
                    && !VENDORED.contains(&name.as_str())
            })
            .collect()
    });
    dirs.sort_unstable();
    dirs.truncate(MAX_DIRS);
    dirs
}

fn join_or_none(items: &[String]) -> String {
    if items.is_empty() {
        "none".to_owned()
    } else {
        items.join(", ")
    }
}

pub(crate) fn render(context: &Context) -> String {
    let mut text = String::from("rasp project context\n");
    let languages: Vec<String> = context
        .languages
        .iter()
        .map(|l| {
            let name = serde_json::to_value(l.language)
                .ok()
                .and_then(|v| v.as_str().map(str::to_owned))
                .unwrap_or_default();
            format!("{name} {}", l.files)
        })
        .collect();
    _ = writeln!(text, "files: {}", context.files);
    _ = writeln!(text, "languages: {}", join_or_none(&languages));
    let managers: Vec<String> = context
        .package_managers
        .iter()
        .map(|m| (*m).to_owned())
        .collect();
    _ = writeln!(text, "package managers: {}", join_or_none(&managers));
    _ = writeln!(
        text,
        "monorepo markers: {}",
        join_or_none(&context.monorepo)
    );
    let config = &context.config;
    _ = writeln!(
        text,
        "config: {} preset={} rules={} overrides={} custom={} excludes={} autofix={}",
        config.file.as_deref().unwrap_or("defaults (no rasp.toml)"),
        config.preset,
        config.rules_configured,
        config.overrides,
        join_or_none(&config.custom_rules),
        join_or_none(&config.excludes),
        config.autofix
    );
    _ = writeln!(
        text,
        "top-level dirs: {}",
        join_or_none(&context.top_level_dirs)
    );
    _ = writeln!(
        text,
        "rasp checks edited files after each write and changed files before stopping; run `rasp explain <rule>` for any finding."
    );
    text
}
