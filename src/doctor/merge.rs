use std::collections::BTreeMap;

use serde_json::{Map, Value, json};

use super::pack::{Category, Custom, Loaded, Meta, NativeOverride, Ruff, Score};
use crate::diagnostic::Severity;

#[derive(Debug, Clone)]
pub(crate) struct Applied {
    pub(crate) name: String,
    pub(crate) version: String,
    pub(crate) source: String,
}

#[derive(Debug, Clone)]
pub(crate) struct ScoreParams {
    pub(crate) version: u32,
    pub(crate) weights: BTreeMap<Category, f64>,
    pub(crate) error: f64,
    pub(crate) warn: f64,
    pub(crate) k: f64,
    pub(crate) caps: BTreeMap<Category, f64>,
}

impl Default for ScoreParams {
    fn default() -> Self {
        Self {
            version: 1,
            weights: Category::ALL
                .into_iter()
                .map(|category| (category, 1.0))
                .collect(),
            error: 3.0,
            warn: 1.0,
            k: 40.0,
            caps: BTreeMap::new(),
        }
    }
}

impl ScoreParams {
    fn apply(&mut self, score: &Score) {
        self.version = score.version;
        self.weights
            .extend(score.weights.iter().map(|(k, v)| (*k, *v)));
        if let Some(severity) = score.severity {
            self.error = severity.error.unwrap_or(self.error);
            self.warn = severity.warn.unwrap_or(self.warn);
        }
        self.k = score.k.unwrap_or(self.k);
        self.caps.extend(score.caps.iter().map(|(k, v)| (*k, *v)));
    }

    pub(crate) fn weight(&self, category: Category) -> f64 {
        self.weights.get(&category).copied().unwrap_or(1.0)
    }
}

#[derive(Debug, Default)]
pub(crate) struct Effective {
    pub(crate) applied: Vec<Applied>,
    pub(crate) not_applied: Vec<Applied>,
    pub(crate) oxlint: Option<Map<String, Value>>,
    pub(crate) native: BTreeMap<String, Value>,
    pub(crate) native_overrides: Vec<NativeOverride>,
    pub(crate) ignore_patterns: Vec<String>,
    pub(crate) custom: Vec<Custom>,
    pub(crate) ruff: Option<Ruff>,
    pub(crate) swiftlint: Option<Map<String, Value>>,
    pub(crate) meta: BTreeMap<String, Meta>,
    pub(crate) origin: BTreeMap<String, String>,
    engine_origin: BTreeMap<&'static str, String>,
    pub(crate) score: ScoreParams,
    pub(crate) turned_off: Vec<String>,
    pub(crate) unsupported: Vec<String>,
}

fn applied(loaded: &Loaded) -> Applied {
    Applied {
        name: loaded.pack.name.clone(),
        version: loaded.pack.version.to_string(),
        source: loaded.source.describe(),
    }
}

fn level_of(setting: &Value) -> Option<Severity> {
    let text = match setting {
        Value::String(level) => Some(level.as_str()),
        Value::Array(items) => items.first().and_then(Value::as_str),
        Value::Object(table) => table.get("level").and_then(Value::as_str),
        _ => None,
    }?;
    serde_json::from_value(Value::String(text.to_owned())).ok()
}

pub(crate) fn is_on(setting: &Value) -> bool {
    level_of(setting).is_some_and(|level| level != Severity::Off)
}

fn object(value: &mut Map<String, Value>, key: &str) -> Map<String, Value> {
    match value.remove(key) {
        Some(Value::Object(map)) => map,
        _ => Map::new(),
    }
}

fn union(target: &mut Vec<Value>, more: &[Value]) {
    for item in more {
        if !target.contains(item) {
            target.push(item.clone());
        }
    }
}

fn merge_oxlint(
    into: &mut Map<String, Value>,
    pack: &Value,
    name: &str,
    origin: &mut BTreeMap<String, String>,
) {
    let Some(pack) = pack.as_object() else {
        return;
    };
    if let Some(Value::Array(plugins)) = pack.get("plugins") {
        let mut current = match into.remove("plugins") {
            Some(Value::Array(items)) => items,
            _ => Vec::new(),
        };
        union(&mut current, plugins);
        drop(into.insert("plugins".to_owned(), Value::Array(current)));
    }
    for key in ["categories", "rules", "settings"] {
        if let Some(Value::Object(more)) = pack.get(key) {
            let mut current = object(into, key);
            for (rule, setting) in more {
                if key == "rules" {
                    drop(origin.insert(rule.clone(), name.to_owned()));
                }
                drop(current.insert(rule.clone(), setting.clone()));
            }
            drop(into.insert(key.to_owned(), Value::Object(current)));
        }
    }
    if let Some(Value::Array(more)) = pack.get("overrides") {
        let mut current = match into.remove("overrides") {
            Some(Value::Array(items)) => items,
            _ => Vec::new(),
        };
        current.extend(more.iter().cloned());
        drop(into.insert("overrides".to_owned(), Value::Array(current)));
    }
}

fn merge_swiftlint(
    into: &mut Map<String, Value>,
    pack: &Value,
    name: &str,
    origin: &mut BTreeMap<String, String>,
) {
    let Some(pack) = pack.as_object() else {
        return;
    };
    for key in ["opt_in_rules", "disabled_rules"] {
        if let Some(Value::Array(more)) = pack.get(key) {
            let mut current = match into.remove(key) {
                Some(Value::Array(items)) => items,
                _ => Vec::new(),
            };
            union(&mut current, more);
            drop(into.insert(key.to_owned(), Value::Array(current)));
        }
    }
    for key in ["rules", "custom_rules"] {
        if let Some(Value::Object(more)) = pack.get(key) {
            let mut current = object(into, key);
            for (rule, setting) in more {
                drop(origin.insert(format!("swiftlint/{rule}"), name.to_owned()));
                drop(current.insert(rule.clone(), setting.clone()));
            }
            drop(into.insert(key.to_owned(), Value::Object(current)));
        }
    }
}

fn merge_ruff(into: &mut Ruff, pack: &Ruff, name: &str, origin: &mut BTreeMap<String, String>) {
    for code in &pack.select {
        if !into.select.contains(code) {
            into.select.push(code.clone());
        }
        drop(origin.insert(format!("ruff/{code}"), name.to_owned()));
    }
    for code in &pack.ignore {
        if !into.ignore.contains(code) {
            into.ignore.push(code.clone());
        }
    }
    into.levels
        .extend(pack.levels.iter().map(|(k, v)| (k.clone(), *v)));
    into.settings
        .extend(pack.settings.iter().map(|(k, v)| (k.clone(), v.clone())));
}

pub(crate) fn merge(
    packs: &[Loaded],
    applies: impl Fn(&Loaded) -> bool,
    user: &BTreeMap<String, Value>,
) -> Effective {
    let mut effective = Effective::default();
    for loaded in packs {
        if !applies(loaded) {
            effective.not_applied.push(applied(loaded));
            continue;
        }
        effective.applied.push(applied(loaded));
        let pack = &loaded.pack;
        let name = format!("{}@{}", pack.name, pack.version);
        for (engine, present) in [
            ("oxlint", pack.oxlint.is_some()),
            ("ruff", pack.ruff.is_some()),
            ("swiftlint", pack.swiftlint.is_some()),
        ] {
            if present {
                _ = effective
                    .engine_origin
                    .entry(engine)
                    .or_insert_with(|| name.clone());
            }
        }
        if let Some(oxlint) = &pack.oxlint {
            merge_oxlint(
                effective.oxlint.get_or_insert_with(Map::new),
                oxlint,
                &name,
                &mut effective.origin,
            );
        }
        if let Some(swiftlint) = &pack.swiftlint {
            merge_swiftlint(
                effective.swiftlint.get_or_insert_with(Map::new),
                swiftlint,
                &name,
                &mut effective.origin,
            );
        }
        if let Some(ruff) = &pack.ruff {
            merge_ruff(
                effective.ruff.get_or_insert_with(Ruff::default),
                ruff,
                &name,
                &mut effective.origin,
            );
        }
        for pattern in &pack.ignore_patterns {
            if !effective.ignore_patterns.contains(pattern) {
                effective.ignore_patterns.push(pattern.clone());
            }
        }
        effective
            .native_overrides
            .extend(pack.overrides.iter().cloned());
        for (rule, setting) in &pack.native {
            drop(effective.origin.insert(rule.clone(), name.clone()));
            drop(effective.native.insert(rule.clone(), setting.clone()));
        }
        for custom in &pack.custom {
            drop(effective.origin.insert(custom.id.clone(), name.clone()));
            effective.custom.retain(|known| known.id != custom.id);
            effective.custom.push(custom.clone());
        }
        effective
            .meta
            .extend(pack.meta.iter().map(|(k, v)| (k.clone(), v.clone())));
        if let Some(score) = &pack.score {
            effective.score.apply(score);
        }
        if !pack.patterns.is_empty() {
            effective.unsupported.push(format!(
                "{} pattern rules from {name} need a newer rasp",
                pack.patterns.len()
            ));
        }
        if !pack.deadcode.is_empty() {
            effective
                .unsupported
                .push(format!("dead code levels from {name} are not run yet"));
        }
    }
    overlay(&mut effective, user);
    effective
}

fn overlay(effective: &mut Effective, user: &BTreeMap<String, Value>) {
    let mut last = BTreeMap::new();
    for (rule, setting) in user {
        if !is_on(setting) {
            effective.turned_off.push(rule.clone());
        }
        drop(
            effective
                .origin
                .insert(rule.clone(), "rasp.toml".to_owned()),
        );
        if let Some(name) = rule.strip_prefix("swiftlint/") {
            let swift = effective.swiftlint.get_or_insert_with(Map::new);
            let mut rules = object(swift, "rules");
            let mut disabled = match swift.remove("disabled_rules") {
                Some(Value::Array(items)) => items,
                _ => Vec::new(),
            };
            if is_on(setting) {
                disabled.retain(|item| item.as_str() != Some(name));
                let severity = if level_of(setting) == Some(Severity::Error) {
                    "error"
                } else {
                    "warning"
                };
                drop(rules.insert(name.to_owned(), json!({ "severity": severity })));
            } else {
                drop(rules.remove(name));
                union(&mut disabled, &[Value::String(name.to_owned())]);
            }
            drop(swift.insert("rules".to_owned(), Value::Object(rules)));
            drop(swift.insert("disabled_rules".to_owned(), Value::Array(disabled)));
        } else if let Some(code) = rule.strip_prefix("ruff/") {
            let ruff = effective.ruff.get_or_insert_with(Ruff::default);
            match level_of(setting) {
                Some(Severity::Off) | None => {
                    if !ruff.ignore.iter().any(|known| known == code) {
                        ruff.ignore.push(code.to_owned());
                    }
                }
                Some(level) => {
                    ruff.ignore.retain(|known| known != code);
                    if !ruff.select.iter().any(|known| known == code) {
                        ruff.select.push(code.to_owned());
                    }
                    _ = ruff.levels.insert(code.to_owned(), level);
                }
            }
        } else if rule.contains('/') {
            let oxlint = effective.oxlint.get_or_insert_with(Map::new);
            let mut rules = object(oxlint, "rules");
            drop(rules.insert(rule.clone(), setting.clone()));
            drop(oxlint.insert("rules".to_owned(), Value::Object(rules)));
        } else {
            drop(effective.native.insert(rule.clone(), setting.clone()));
            drop(last.insert(rule.clone(), setting.clone()));
        }
    }
    if !last.is_empty() {
        effective.native_overrides.push(NativeOverride {
            files: vec!["**".to_owned()],
            rules: last,
        });
    }
}

impl Effective {
    pub(crate) fn pack_for(&self, rule: &str, source: Option<&str>) -> Option<String> {
        self.origin
            .get(rule)
            .or_else(|| source.and_then(|engine| self.engine_origin.get(engine)))
            .cloned()
    }

    pub(crate) fn category(&self, rule: &str) -> Category {
        if let Some(category) = self.meta.get(rule).and_then(|meta| meta.category) {
            return category;
        }
        if let Some(code) = rule.strip_prefix("ruff/") {
            return ruff_category(code);
        }
        Category::Maintainability
    }

    pub(crate) fn ruff_level(&self, code: &str) -> Severity {
        self.ruff
            .as_ref()
            .and_then(|ruff| {
                ruff.levels
                    .iter()
                    .filter(|(prefix, _)| code.starts_with(prefix.as_str()))
                    .max_by_key(|(prefix, _)| prefix.len())
                    .map(|(_, level)| *level)
            })
            .unwrap_or(Severity::Error)
    }

    pub(crate) fn levels(&self) -> BTreeMap<String, Severity> {
        let mut levels = BTreeMap::new();
        let oxlint = self
            .oxlint
            .as_ref()
            .and_then(|oxlint| oxlint.get("rules"))
            .and_then(Value::as_object);
        for (rule, setting) in self.native.iter().chain(oxlint.into_iter().flatten()) {
            if let Some(level) = level_of(setting) {
                _ = levels.insert(rule.clone(), level);
            }
        }
        for custom in &self.custom {
            _ = levels.insert(custom.id.clone(), custom.level.unwrap_or(Severity::Warn));
        }
        if let Some(ruff) = &self.ruff {
            for code in ruff
                .select
                .iter()
                .filter(|code| !ruff.ignore.contains(code))
            {
                _ = levels.insert(format!("ruff/{code}"), self.ruff_level(code));
            }
        }
        if let Some(swift) = &self.swiftlint {
            let list = |key: &str| {
                swift
                    .get(key)
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            };
            for rule in list("opt_in_rules") {
                _ = levels.insert(format!("swiftlint/{rule}"), Severity::Warn);
            }
            for (rule, setting) in swift
                .get("rules")
                .and_then(Value::as_object)
                .into_iter()
                .flatten()
            {
                let level = if setting.get("severity").and_then(Value::as_str) == Some("error") {
                    Severity::Error
                } else {
                    Severity::Warn
                };
                _ = levels.insert(format!("swiftlint/{rule}"), level);
            }
            for rule in list("disabled_rules") {
                _ = levels.insert(format!("swiftlint/{rule}"), Severity::Off);
            }
        }
        levels.retain(|_, level| *level != Severity::Off);
        levels
    }
}

fn ruff_category(code: &str) -> Category {
    let prefix: String = code.chars().take_while(char::is_ascii_alphabetic).collect();
    match prefix.as_str() {
        "S" => Category::Security,
        "F" | "B" | "E" | "PLE" | "ASYNC" | "BLE" | "TRY" | "RUF" => Category::Correctness,
        "PERF" => Category::Performance,
        "ARG" | "ERA" => Category::DeadCode,
        _ => Category::Maintainability,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doctor::pack::Resolver;

    fn effective(specs: &[&str], user: &[(&str, Value)]) -> Effective {
        let specs: Vec<crate::doctor::config::PackEntry> = specs
            .iter()
            .map(|s| crate::doctor::config::PackEntry::Spec((*s).to_owned()))
            .collect();
        let packs = Resolver::new(std::path::Path::new("."))
            .unwrap()
            .resolve(&specs)
            .unwrap();
        let user = user
            .iter()
            .map(|(k, v)| ((*k).to_owned(), v.clone()))
            .collect();
        merge(&packs, |_| true, &user)
    }

    #[test]
    fn later_packs_add_plugins_and_rules_to_earlier_ones() {
        let merged = effective(&["rasp/next@^1"], &[]);
        assert_eq!(
            merged.category("nextjs/no-img-element"),
            Category::Performance
        );
        let oxlint = merged.oxlint.unwrap();
        let plugins = oxlint["plugins"].as_array().unwrap();
        for plugin in ["eslint", "react", "nextjs"] {
            assert!(plugins.contains(&json!(plugin)), "{plugins:?}");
        }
        assert!(oxlint["rules"].get("nextjs/no-img-element").is_some());
        assert!(oxlint["rules"].get("eslint/no-debugger").is_some());
    }

    #[test]
    fn rasp_toml_rules_are_the_last_overlay_and_are_listed_when_off() {
        let merged = effective(
            &["rasp/strict@^1"],
            &[
                ("eslint/no-debugger", json!("off")),
                ("secrets", json!("warn")),
            ],
        );
        assert_eq!(
            merged.oxlint.unwrap()["rules"]["eslint/no-debugger"],
            json!("off")
        );
        assert_eq!(merged.native["secrets"], json!("warn"));
        assert_eq!(merged.turned_off, ["eslint/no-debugger"]);
        assert_eq!(merged.origin["secrets"], "rasp.toml");
    }

    #[test]
    fn native_rules_in_rasp_toml_become_the_last_override() {
        let merged = effective(&["rasp/strict@^1"], &[("max-lines", json!("off"))]);
        let last = merged.native_overrides.last().unwrap();
        assert_eq!(last.files, ["**"]);
        assert_eq!(last.rules["max-lines"], json!("off"));
        assert!(
            merged.native_overrides.len() > 1,
            "the pack's own overrides come first"
        );
        assert!(merged.ignore_patterns.contains(&"**/*.min.js".to_owned()));
    }

    #[test]
    fn ruff_levels_pick_the_longest_matching_prefix() {
        let merged = effective(&["rasp/strict@^1"], &[]);
        assert_eq!(merged.ruff_level("BLE001"), Severity::Warn);
        assert_eq!(merged.ruff_level("F401"), Severity::Error);
    }
}
