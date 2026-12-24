use std::path::PathBuf;
use std::process::{Command, Stdio};

use anyhow::{Context as _, Result, bail};
use serde_json::{Map, Value as Json};

use super::{Files, Removal, Source};

const TARGET: &str = ".oxlintrc.json";
const DEFAULT_PLUGINS: &[&str] = &["typescript", "unicorn", "oxc"];
const FLAT: &[&str] = &[
    "eslint.config.js",
    "eslint.config.mjs",
    "eslint.config.cjs",
    "eslint.config.ts",
    "eslint.config.mts",
    "eslint.config.cts",
];
const LEGACY: &[&str] = &[
    ".eslintrc.js",
    ".eslintrc.cjs",
    ".eslintrc.yaml",
    ".eslintrc.yml",
    ".eslintrc.json",
    ".eslintrc",
];
const SETTINGS: &[&str] = &["react", "jsx-a11y", "next", "jsdoc", "vitest"];
const SHOWN: usize = 8;
static EMPTY: std::sync::LazyLock<Map<String, Json>> = std::sync::LazyLock::new(Map::new);

#[derive(Default)]
struct Converted {
    plugins: Vec<&'static str>,
    config: Map<String, Json>,
}

impl Converted {
    fn plugin(&mut self, plugin: &'static str) {
        if !DEFAULT_PLUGINS.contains(&plugin) && !self.plugins.contains(&plugin) {
            self.plugins.push(plugin);
        }
    }
}

fn names(label: &str, names: &[String]) -> String {
    if names.len() > SHOWN {
        crate::style::plural(names.len(), label.trim_end_matches('s'))
    } else {
        format!("{label} {}", names.join(", "))
    }
}

fn level(value: &Json) -> Option<&'static str> {
    match value {
        Json::Number(number) => match number.as_u64()? {
            0 => Some("off"),
            1 => Some("warn"),
            2 => Some("error"),
            _ => None,
        },
        Json::String(text) => match text.as_str() {
            "off" => Some("off"),
            "warn" => Some("warn"),
            "error" => Some("error"),
            _ => None,
        },
        _ => None,
    }
}

fn rule_value(value: &Json) -> Option<(&'static str, Json)> {
    match value {
        Json::Array(items) => {
            let (first, options) = items.split_first()?;
            let level = level(first)?;
            if options.is_empty() {
                return Some((level, Json::from(level)));
            }
            let mut converted = vec![Json::from(level)];
            converted.extend(options.iter().cloned());
            Some((level, Json::Array(converted)))
        }
        other => level(other).map(|level| (level, Json::from(level))),
    }
}

fn rules(
    rules: &Map<String, Json>,
    scope: &str,
    source: &mut Source,
    plugins: &mut Vec<&'static str>,
) -> (Map<String, Json>, Vec<String>) {
    let mut converted = Map::new();
    let mut imported = Vec::new();
    for (name, value) in rules {
        let what = format!("{scope}rule {name}");
        let Some((level, value)) = rule_value(value) else {
            source.lost(what, "not a valid ESLint rule setting");
            continue;
        };
        match crate::oxlint::rule(name) {
            Some((canonical, plugin)) => {
                if let Some(plugin) = plugin
                    && !DEFAULT_PLUGINS.contains(&plugin)
                    && !plugins.contains(&plugin)
                {
                    plugins.push(plugin);
                }
                imported.push(canonical.clone());
                drop(converted.insert(canonical, value));
            }
            None if level == "off" => {
                source.dropped(what, "turned off, and oxlint does not have it either");
            }
            None => source.lost(what, "oxlint does not implement it"),
        }
    }
    (converted, imported)
}

fn strings(value: &Json) -> Vec<String> {
    match value {
        Json::String(text) => vec![text.clone()],
        Json::Array(items) => items
            .iter()
            .filter_map(|item| item.as_str().map(str::to_owned))
            .collect(),
        _ => Vec::new(),
    }
}

fn global(value: &Json) -> Option<&'static str> {
    match value {
        Json::Bool(true) => Some("writable"),
        Json::Bool(false) => Some("readonly"),
        Json::String(text) => match text.as_str() {
            "writable" | "writeable" | "true" => Some("writable"),
            "readonly" | "readable" | "false" => Some("readonly"),
            "off" => Some("off"),
            _ => None,
        },
        _ => None,
    }
}

fn globals(value: &Json, scope: &str, source: &mut Source) -> Map<String, Json> {
    let mut converted = Map::new();
    for (name, setting) in value.as_object().into_iter().flatten() {
        match global(setting) {
            Some(setting) => {
                drop(converted.insert(name.clone(), Json::from(setting)));
            }
            None => source.lost(
                format!("{scope}global {name}"),
                "not readonly, writable or off",
            ),
        }
    }
    converted
}

fn plugin_list(value: &Json, scope: &str, source: &mut Source, out: &mut Converted) {
    for name in strings(value) {
        let what = format!("{scope}plugin {name}");
        if name == "prettier" {
            source.dropped(what, "rasp fmt formats files instead");
            continue;
        }
        match crate::oxlint::plugin(&name) {
            Some(plugin) => out.plugin(plugin),
            None => source.lost(
                what,
                "oxlint has no built-in version; keep ESLint as a pipeline task for its rules",
            ),
        }
    }
}

fn extends(value: &Json, source: &mut Source, out: &mut Converted) {
    for name in strings(value) {
        let what = format!("extends {name}");
        if name == "eslint:recommended" {
            source.dropped(
                what,
                "oxlint runs its correctness rules by default, which cover most of it",
            );
        } else if matches!(
            name.as_str(),
            "prettier" | "eslint-config-prettier" | "plugin:prettier/recommended"
        ) {
            source.dropped(
                what,
                "it turns off style rules, and rasp fmt formats instead",
            );
        } else if let Some(plugin) = name
            .strip_prefix("plugin:")
            .and_then(|rest| rest.rsplit_once('/'))
            .and_then(|(plugin, _)| crate::oxlint::plugin(plugin))
        {
            out.plugin(plugin);
            source.lost(
                what,
                format!(
                    "the preset's rules are not expanded; the {plugin} plugin is on, so set the rules you rely on"
                ),
            );
        } else {
            source.lost(
                what,
                "a shared config whose rules are not expanded; copy the rules you rely on",
            );
        }
    }
}

fn override_entry(
    index: usize,
    entry: &Map<String, Json>,
    source: &mut Source,
    out: &mut Converted,
) -> Option<Json> {
    let scope = format!("overrides[{index}] ");
    let mut converted = Map::new();
    for (key, value) in entry {
        match key.as_str() {
            "files" => {
                drop(converted.insert("files".to_owned(), Json::from(strings(value))));
            }
            "excludedFiles" => {
                drop(converted.insert("excludeFiles".to_owned(), Json::from(strings(value))));
            }
            "rules" => {
                let mut plugins = Vec::new();
                let (rules, _) = rules(
                    value.as_object().unwrap_or(&EMPTY),
                    &scope,
                    source,
                    &mut plugins,
                );
                for plugin in plugins {
                    out.plugin(plugin);
                }
                drop(converted.insert("rules".to_owned(), Json::Object(rules)));
            }
            "env" => {
                drop(converted.insert("env".to_owned(), value.clone()));
            }
            "globals" => {
                drop(converted.insert(
                    "globals".to_owned(),
                    Json::Object(globals(value, &scope, source)),
                ));
            }
            "plugins" => plugin_list(value, &scope, source, out),
            "parser" | "parserOptions" => source.dropped(
                format!("{scope}{key}"),
                "oxlint parses JavaScript, TypeScript and JSX itself",
            ),
            other => source.lost(
                format!("{scope}{other}"),
                "oxlint overrides have no equivalent",
            ),
        }
    }
    converted
        .contains_key("files")
        .then_some(Json::Object(converted))
}

fn convert(config: &Map<String, Json>, source: &mut Source) -> Converted {
    let mut out = Converted::default();
    let mut imported = Vec::new();
    for (key, value) in config {
        match key.as_str() {
            "rules" => {
                let mut plugins = Vec::new();
                let (rules, names_imported) = rules(
                    value.as_object().unwrap_or(&EMPTY),
                    "",
                    source,
                    &mut plugins,
                );
                for plugin in plugins {
                    out.plugin(plugin);
                }
                if !names_imported.is_empty() {
                    imported.push(names("rules", &names_imported));
                }
                drop(out.config.insert("rules".to_owned(), Json::Object(rules)));
            }
            "env" => {
                let enabled: Vec<String> = value
                    .as_object()
                    .into_iter()
                    .flatten()
                    .map(|(name, _)| name.clone())
                    .collect();
                imported.push(names("env", &enabled));
                drop(out.config.insert("env".to_owned(), value.clone()));
            }
            "globals" => {
                let converted = globals(value, "", source);
                let shown: Vec<String> = converted.keys().cloned().collect();
                imported.push(names("globals", &shown));
                drop(
                    out.config
                        .insert("globals".to_owned(), Json::Object(converted)),
                );
            }
            "ignorePatterns" => {
                let patterns = strings(value);
                imported.push(names("ignorePatterns", &patterns));
                drop(
                    out.config
                        .insert("ignorePatterns".to_owned(), Json::from(patterns)),
                );
            }
            "settings" => {
                let mut kept = Map::new();
                for (name, setting) in value.as_object().into_iter().flatten() {
                    if !SETTINGS.contains(&name.as_str()) {
                        source.lost(format!("settings {name}"), "oxlint reads no such setting");
                    } else if let Some(readable) = readable_setting(name, setting, source) {
                        drop(kept.insert(name.clone(), readable));
                    }
                }
                if !kept.is_empty() {
                    imported.push(names("settings", &kept.keys().cloned().collect::<Vec<_>>()));
                    drop(out.config.insert("settings".to_owned(), Json::Object(kept)));
                }
            }
            "plugins" => plugin_list(value, "", source, &mut out),
            "extends" => extends(value, source, &mut out),
            "overrides" => {
                let converted: Vec<Json> = value
                    .as_array()
                    .into_iter()
                    .flatten()
                    .enumerate()
                    .filter_map(|(index, entry)| {
                        override_entry(index, entry.as_object()?, source, &mut out)
                    })
                    .collect();
                imported.push(crate::style::plural(converted.len(), "override"));
                drop(
                    out.config
                        .insert("overrides".to_owned(), Json::Array(converted)),
                );
            }
            "root" | "$schema" => source.dropped(key.clone(), "oxlint does not need it"),
            "parser" | "parserOptions" => source.dropped(
                key.clone(),
                "oxlint parses JavaScript, TypeScript and JSX itself",
            ),
            "reportUnusedDisableDirectives" => source.lost(
                key.clone(),
                "pass --report-unused-disable-directives to rasp lint instead",
            ),
            other => source.lost(other.to_owned(), "oxlint has no equivalent"),
        }
    }
    if !out.plugins.is_empty() {
        imported.push(format!("plugins {}", out.plugins.join(", ")));
    }
    for item in imported {
        source.imported(item);
    }
    out
}

fn merge_map(
    existing: &mut Map<String, Json>,
    incoming: Map<String, Json>,
    section: &str,
    source: &mut Source,
) {
    for (key, value) in incoming {
        match existing.get(&key) {
            Some(current) if *current == value => {}
            Some(current) => source.lost(
                format!("{section} {key}"),
                format!("{TARGET} already sets it to {current}"),
            ),
            None => {
                drop(existing.insert(key, value));
            }
        }
    }
}

fn merge(existing: &mut Map<String, Json>, converted: Converted, source: &mut Source) {
    if !converted.plugins.is_empty() {
        let mut plugins: Vec<String> = existing.get("plugins").map_or_else(
            || DEFAULT_PLUGINS.iter().map(|p| (*p).to_owned()).collect(),
            strings,
        );
        for plugin in converted.plugins {
            if !plugins.iter().any(|p| p == plugin) {
                plugins.push(plugin.to_owned());
            }
        }
        drop(existing.insert("plugins".to_owned(), Json::from(plugins)));
    }
    for (key, value) in converted.config {
        match (key.as_str(), value) {
            ("ignorePatterns", Json::Array(items)) => {
                let list = existing
                    .entry("ignorePatterns")
                    .or_insert_with(|| Json::Array(Vec::new()));
                if let Json::Array(list) = list {
                    for item in items {
                        if !list.contains(&item) {
                            list.push(item);
                        }
                    }
                }
            }
            ("overrides", Json::Array(items)) => {
                let list = existing
                    .entry("overrides")
                    .or_insert_with(|| Json::Array(Vec::new()));
                if let Json::Array(list) = list {
                    list.extend(items);
                }
            }
            (section, Json::Object(map)) => {
                let entry = existing
                    .entry(section)
                    .or_insert_with(|| Json::Object(Map::new()));
                if let Json::Object(entry) = entry {
                    merge_map(entry, map, section, source);
                }
            }
            (section, value) => {
                drop(existing.insert(section.to_owned(), value));
            }
        }
    }
}

fn parse_legacy(name: &str, text: &str) -> Result<Json> {
    let yaml = || serde_yaml_ng::from_str::<Json>(text).with_context(|| format!("invalid {name}"));
    match name {
        ".eslintrc.yaml" | ".eslintrc.yml" => yaml(),
        ".eslintrc" => json5::from_str(text).or_else(|_| yaml()),
        _ => json5::from_str(text).with_context(|| format!("invalid {name}")),
    }
}

fn readable_setting(name: &str, setting: &Json, source: &mut Source) -> Option<Json> {
    let readable = |setting: Json| {
        let settings = Map::from_iter([(name.to_owned(), setting)]);
        crate::oxlint::validate(&serde_json::json!({ "settings": settings })).is_ok()
    };
    let Some(options) = setting.as_object() else {
        source.lost(
            format!("settings {name}"),
            format!("oxlint cannot read `{setting}`"),
        );
        return None;
    };
    let mut kept = Map::new();
    for (key, value) in options {
        let option = Map::from_iter([(key.clone(), value.clone())]);
        if readable(Json::Object(option)) {
            drop(kept.insert(key.clone(), value.clone()));
        } else if name == "react" && key == "version" && value == "detect" {
            source.dropped(
                "settings react.version",
                "oxlint does not look up the installed version",
            );
        } else {
            source.lost(
                format!("settings {name}.{key}"),
                format!("oxlint cannot read `{value}`"),
            );
        }
    }
    (!kept.is_empty() || options.is_empty()).then_some(Json::Object(kept))
}

fn existing_target(files: &Files) -> Result<Map<String, Json>> {
    let Some(text) = files.read(&files.path(TARGET))? else {
        return Ok(Map::new());
    };
    match serde_json::from_str::<Json>(&text) {
        Ok(Json::Object(map)) => Ok(map),
        Ok(_) => bail!("{TARGET} is not a JSON object"),
        Err(_) if json5::from_str::<Json>(&text).is_ok() => bail!(
            "{TARGET} has comments, which writing it would lose; merge by hand (see `rasp config migrate --dry-run` after moving it aside)"
        ),
        Err(error) => Err(error).with_context(|| format!("invalid {TARGET}")),
    }
}

fn npx() -> Option<PathBuf> {
    let names: &[&str] = if cfg!(windows) {
        &["npx.cmd", "npx.exe"]
    } else {
        &["npx"]
    };
    std::env::split_paths(&std::env::var_os("PATH")?)
        .flat_map(|dir| names.iter().map(move |name| dir.join(name)))
        .find(|path| path.is_file())
}

fn flat_config(files: &mut Files, sources: &mut Vec<Source>, name: &str) -> Result<()> {
    let mut source = Source::new(name, TARGET);
    let version = crate::oxlint::VERSION;
    let merge = files.has(TARGET);
    let shown = format!(
        "npx @oxlint/migrate@{version} --js-plugins=false --details{} {name}",
        if merge { " --merge" } else { "" }
    );
    let Some(npx) = npx() else {
        source.lost(
            name,
            format!(
                "a JavaScript config, which needs Node to read; install Node and run `{shown}`"
            ),
        );
        sources.push(source);
        return Ok(());
    };
    let scratch = tempfile::tempdir()?;
    let output = scratch.path().join(TARGET);
    if let Some(text) = files.read(&files.path(TARGET))? {
        std::fs::write(&output, text)?;
    }
    let mut args: Vec<std::ffi::OsString> = vec![
        "--yes".into(),
        format!("@oxlint/migrate@{version}").into(),
        "--js-plugins=false".into(),
        "--details".into(),
        "--output-file".into(),
        output.clone().into(),
    ];
    if merge {
        args.push("--merge".into());
    }
    args.push(name.into());
    let status = Command::new(npx)
        .args(args)
        .current_dir(files.path(""))
        .stdout(Stdio::from(std::io::stderr()))
        .status()
        .with_context(|| format!("cannot run `{shown}`"))?;
    if !status.success() {
        bail!(
            "`{shown}` failed with {status}. It loads {name} with Node, so every package {name} imports must be installed: run your package manager's install, then rasp config migrate again"
        );
    }
    let mut text =
        std::fs::read_to_string(&output).with_context(|| format!("`{shown}` wrote no {TARGET}"))?;
    if !text.ends_with('\n') {
        text.push('\n');
    }
    files.write(files.path(TARGET), text);
    source.imported(format!(
        "rules, plugins and settings with `{shown}`, which lists the rules it skipped above"
    ));
    source.dropped(
        name,
        "rasp does not delete a JavaScript config; remove it once you have checked the result",
    );
    sources.push(source);
    Ok(())
}

pub(crate) fn import(files: &mut Files, sources: &mut Vec<Source>) -> Result<()> {
    if let Some(name) = FLAT.iter().find(|name| files.has(name)) {
        return flat_config(files, sources, name);
    }
    let found = LEGACY.iter().find(|name| files.has(name));
    let (label, config, removal) = match found {
        Some(name @ (&".eslintrc.js" | &".eslintrc.cjs")) => {
            let mut source = Source::new(*name, TARGET);
            source.lost(
                *name,
                "a JavaScript config; convert it with `npx @eslint/migrate-config` and rerun",
            );
            sources.push(source);
            return Ok(());
        }
        Some(name) => {
            let path = files.path(name);
            let text = files.read(&path)?.unwrap_or_default();
            (
                (*name).to_owned(),
                parse_legacy(name, &text)?,
                Removal::File(path),
            )
        }
        None => {
            let Some(text) = files.read(&files.path("package.json"))? else {
                return Ok(());
            };
            let package: Json = serde_json::from_str(&text).context("invalid package.json")?;
            let Some(config) = package.get("eslintConfig") else {
                return Ok(());
            };
            (
                "eslintConfig in package.json".to_owned(),
                config.clone(),
                Removal::PackageKey("eslintConfig"),
            )
        }
    };
    let Json::Object(config) = config else {
        bail!("{label} is not a JSON object");
    };
    let mut source = Source::new(label, TARGET);
    source.removal = Some(removal);
    let converted = convert(&config, &mut source);
    let mut target = existing_target(files)?;
    merge(&mut target, converted, &mut source);
    let value = Json::Object(target);
    crate::oxlint::validate(&value)?;
    let mut text = serde_json::to_string_pretty(&value)?;
    text.push('\n');
    files.write(files.path(TARGET), text);
    sources.push(source);
    Ok(())
}

#[cfg(all(test, feature = "js"))]
mod tests {
    use serde_json::json;

    use super::{Source, convert, rule_value};

    #[test]
    fn normalizes_rule_levels() {
        assert_eq!(rule_value(&json!(2)).unwrap().1, json!("error"));
        assert_eq!(
            rule_value(&json!(["warn", { "max": 4 }])).unwrap().1,
            json!(["warn", { "max": 4 }])
        );
        assert_eq!(rule_value(&json!([1])).unwrap().1, json!("warn"));
        assert!(rule_value(&json!("sometimes")).is_none());
    }

    #[test]
    fn maps_rules_plugins_and_overrides_to_oxlint() {
        let config = json!({
            "root": true,
            "env": { "browser": true },
            "plugins": ["react", "@typescript-eslint", "local-rules"],
            "extends": ["eslint:recommended", "plugin:react/recommended", "airbnb"],
            "rules": {
                "no-debugger": 2,
                "@typescript-eslint/no-explicit-any": ["warn"],
                "react-hooks/exhaustive-deps": "error",
                "local-rules/no-foo": "error",
                "import/no-unresolved": "off"
            },
            "overrides": [{ "files": "*.test.ts", "excludedFiles": "e2e/**", "rules": { "no-console": "off" } }],
            "ignorePatterns": "dist/"
        });
        let mut source = Source::new(".eslintrc.json", ".oxlintrc.json");
        let converted = convert(config.as_object().unwrap(), &mut source);
        assert_eq!(converted.plugins, ["react"]);
        assert_eq!(
            converted.config["rules"],
            json!({
                "no-debugger": "error",
                "typescript/no-explicit-any": "warn",
                "react/exhaustive-deps": "error"
            })
        );
        assert_eq!(
            converted.config["overrides"],
            json!([{ "files": ["*.test.ts"], "excludeFiles": ["e2e/**"], "rules": { "no-console": "off" } }])
        );
        assert_eq!(converted.config["ignorePatterns"], json!(["dist/"]));
        let lost: Vec<&str> = source
            .skipped
            .iter()
            .filter(|skip| skip.lost)
            .map(|skip| skip.what.as_str())
            .collect();
        assert_eq!(
            lost,
            [
                "plugin local-rules",
                "extends plugin:react/recommended",
                "extends airbnb",
                "rule local-rules/no-foo"
            ]
        );
        crate::oxlint::validate(&serde_json::Value::Object(converted.config)).unwrap();
    }
}
