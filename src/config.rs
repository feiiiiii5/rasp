use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use globset::{Glob, GlobSet, GlobSetBuilder};
use schemars::JsonSchema;
use serde::{Deserialize, Deserializer};

use crate::diagnostic::Severity;

pub(crate) const FILE_NAMES: [&str; 2] = ["rasp.toml", ".rasp.toml"];

pub(crate) fn is_config_name(name: &str, case_insensitive: bool) -> bool {
    FILE_NAMES
        .iter()
        .any(|known| *known == name || case_insensitive && known.eq_ignore_ascii_case(name))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Preset {
    #[default]
    Recommended,
    Strict,
    None,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(untagged)]
pub(crate) enum RuleSetting {
    Level(Severity),
    Table(RuleTable),
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
pub(crate) struct RuleTable {
    pub(crate) level: Option<Severity>,
    #[serde(flatten)]
    #[schemars(with = "OpenTable")]
    pub(crate) options: toml::Table,
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Files {
    #[serde(default)]
    pub(crate) exclude: Vec<String>,
    #[serde(default)]
    pub(crate) vendored: bool,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Override {
    pub(crate) files: Vec<String>,
    #[serde(default)]
    pub(crate) rules: BTreeMap<String, RuleSetting>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct CustomRule {
    pub(crate) id: String,
    pub(crate) pattern: String,
    pub(crate) message: String,
    #[serde(default)]
    pub(crate) files: Vec<String>,
    #[serde(default = "default_error")]
    pub(crate) level: Severity,
    pub(crate) replace: Option<String>,
}

#[derive(Debug, Clone, Copy, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Agents {
    #[serde(default = "default_true")]
    pub(crate) autofix: bool,
}

impl Default for Agents {
    fn default() -> Self {
        Self { autofix: true }
    }
}

const fn default_true() -> bool {
    true
}

const fn default_error() -> Severity {
    Severity::Error
}

pub(crate) type OpenTable = BTreeMap<String, serde_json::Value>;

use crate::fmt::FmtOptions;

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct FmtOverride {
    pub(crate) files: Vec<String>,
    #[serde(default)]
    pub(crate) exclude_files: Vec<String>,
    #[serde(default)]
    pub(crate) options: FmtOptions,
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct FmtConfig {
    #[serde(default)]
    pub(crate) python: FmtOptions,
    #[serde(default)]
    pub(crate) javascript: FmtOptions,
    #[serde(default)]
    pub(crate) json: FmtOptions,
    #[serde(default)]
    pub(crate) markdown: FmtOptions,
    #[serde(default)]
    pub(crate) css: FmtOptions,
    #[serde(default)]
    pub(crate) html: FmtOptions,
    #[serde(default)]
    pub(crate) yaml: FmtOptions,
    #[serde(default)]
    pub(crate) toml: FmtOptions,
    #[serde(default)]
    pub(crate) graphql: FmtOptions,
    #[serde(default)]
    pub(crate) shell: crate::tools::ShellFormat,
    #[serde(default)]
    pub(crate) go: crate::tools::GoFormat,
    #[serde(default)]
    pub(crate) java: crate::tools::JavaFormat,
    #[serde(default)]
    pub(crate) overrides: Vec<FmtOverride>,
    #[serde(flatten)]
    pub(crate) options: FmtOptions,
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(title = "rasp.toml")]
pub(crate) struct Config {
    #[serde(rename = "$schema", default)]
    _schema: Option<String>,
    #[serde(rename = "root", default)]
    _root: bool,
    #[serde(default)]
    pub(crate) preset: Preset,
    #[serde(default)]
    pub(crate) files: Files,
    #[serde(default)]
    pub(crate) rules: BTreeMap<String, RuleSetting>,
    #[serde(default)]
    pub(crate) overrides: Vec<Override>,
    #[serde(default)]
    pub(crate) custom: Vec<CustomRule>,
    #[serde(default)]
    pub(crate) agents: Agents,
    #[serde(default)]
    pub(crate) fmt: FmtConfig,
    #[serde(default)]
    pub(crate) loc: crate::loc::LocConfig,
    #[serde(default)]
    pub(crate) lint: LintConfig,
    #[serde(default)]
    #[schemars(extend("propertyNames" = { "enum": crate::hooks::config::GIT_HOOKS }))]
    pub(crate) hooks: crate::hooks::config::Hooks,
    #[serde(default)]
    #[schemars(extend("propertyNames" = { "pattern": "^[^#^][^#]*$" }))]
    pub(crate) tasks: BTreeMap<String, crate::pipeline::config::Task>,
    #[serde(default)]
    pub(crate) pipelines: BTreeMap<String, crate::pipeline::config::Pipeline>,
    #[serde(default)]
    pub(crate) env: crate::env::EnvConfig,
    #[serde(rename = "schema", default)]
    _schema_settings: crate::schema::SchemaConfig,
    #[serde(default)]
    pub(crate) i18n: crate::i18n::config::I18nConfig,
    #[serde(default)]
    pub(crate) audit: crate::audit::config::AuditConfig,
    #[serde(default)]
    pub(crate) doctor: crate::doctor::config::DoctorConfig,
    #[serde(default)]
    pub(crate) limits: Limits,
}

#[derive(Debug, Clone, Copy, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Limits {
    #[serde(default = "Limits::default_timeout")]
    pub(crate) timeout: u64,
    #[serde(default = "Limits::default_memory")]
    pub(crate) memory: u64,
    #[serde(default)]
    pub(crate) total_memory: Option<u64>,
}

impl Limits {
    const fn default_timeout() -> u64 {
        120
    }

    const fn default_memory() -> u64 {
        4096
    }
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            timeout: Self::default_timeout(),
            memory: Self::default_memory(),
            total_memory: None,
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct LintConfig {
    #[serde(default)]
    #[schemars(with = "OpenTable")]
    pub(crate) python: toml::Table,
    #[serde(default)]
    pub(crate) cpp: crate::tools::CppLint,
    #[serde(default)]
    pub(crate) java: crate::tools::JavaLint,
    #[serde(default)]
    pub(crate) terraform: crate::tools::TerraformLint,
    #[serde(default)]
    pub(crate) links: crate::tools::LinksLint,
}

#[derive(Debug)]
pub(crate) struct Loaded {
    pub(crate) config: Config,
    pub(crate) root: PathBuf,
}

impl Config {
    pub(crate) fn parse(text: &str, origin: &Path) -> Result<Self> {
        Self::from_table(table(text, origin)?, origin)
    }

    fn from_table(table: toml::Table, origin: &Path) -> Result<Self> {
        #[cfg(debug_assertions)]
        let checked = toml::Value::Table(table.clone());
        let config: Self = toml::Value::Table(table)
            .try_into()
            .map_err(|error: toml::de::Error| anyhow::anyhow!(one_line(&error)))
            .with_context(|| format!("invalid config {}", origin.display()))?;
        config.check_names_and_limits()?;
        #[cfg(debug_assertions)]
        schema_agrees(&checked, origin)?;
        for custom in &config.custom {
            if regex::Regex::new(&custom.pattern).is_err() {
                bail!("custom rule `{}` has an invalid pattern", custom.id);
            }
        }
        Ok(config)
    }

    fn check_names_and_limits(&self) -> Result<()> {
        let custom: Vec<&str> = self.custom.iter().map(|rule| rule.id.as_str()).collect();
        crate::rules::check_ids(self.rules.keys(), " in [rules]", &custom)?;
        for item in &self.overrides {
            crate::rules::check_ids(item.rules.keys(), " in [[overrides]] rules", &custom)?;
        }
        let hooks = crate::hooks::config::GIT_HOOKS;
        if let Some(name) = self
            .hooks
            .keys()
            .find(|name| !hooks.contains(&name.as_str()))
        {
            bail!(
                "`[hooks.{name}]` is not a git hook; known hooks are {}",
                hooks.join(", ")
            );
        }
        if let Some(name) = self
            .tasks
            .keys()
            .find(|name| name.is_empty() || name.contains('#') || name.starts_with('^'))
        {
            bail!("task name `{name}` may not be empty, contain `#` or start with `^`");
        }
        for (name, pipeline) in &self.pipelines {
            if pipeline.tasks.is_empty() {
                bail!("pipeline `{name}` has no tasks");
            }
            if pipeline.parallel == Some(0) {
                bail!("pipeline `{name}` sets parallel = 0; use 1 or more");
            }
        }
        Ok(())
    }

    pub(crate) fn setting(&self, rule: &str) -> Option<&RuleSetting> {
        self.rules.get(rule)
    }
}

impl RuleSetting {
    pub(crate) const fn level(&self) -> Option<Severity> {
        match self {
            Self::Level(level) => Some(*level),
            Self::Table(table) => table.level,
        }
    }

    pub(crate) const fn options(&self) -> Option<&toml::Table> {
        match self {
            Self::Level(_) => None,
            Self::Table(table) => Some(&table.options),
        }
    }
}

struct Layers {
    root: PathBuf,
    files: Vec<(PathBuf, Result<toml::Table>)>,
}

fn layers(start: &Path, explicit: Option<&Path>) -> Result<Layers> {
    if let Some(path) = explicit {
        let text = crate::engine::read_text(path)
            .with_context(|| format!("cannot read {}", path.display()))?;
        let root = match path.parent() {
            Some(dir) if dir.as_os_str().is_empty() => PathBuf::from("."),
            Some(dir) => dir.to_path_buf(),
            None => start.to_path_buf(),
        };
        return Ok(Layers {
            root,
            files: vec![(path.to_path_buf(), table(&text, path))],
        });
    }
    let mut root = None;
    let mut files = Vec::new();
    let mut boundary = None;
    let mut dir = Some(start);
    while let Some(current) = dir {
        if let Some(candidate) = FILE_NAMES
            .iter()
            .map(|name| current.join(name))
            .find(|candidate| candidate.is_file())
        {
            let text = crate::engine::read_text(&candidate)
                .with_context(|| format!("cannot read {}", candidate.display()))?;
            let parsed = table(&text, &candidate);
            let stop = parsed
                .as_ref()
                .is_ok_and(|t| t.get("root").and_then(toml::Value::as_bool) == Some(true));
            if root.is_none() {
                root = Some(current.to_path_buf());
            }
            files.push((candidate, parsed));
            if stop {
                break;
            }
        }
        if current.join(".git").exists() {
            boundary = Some(current.to_path_buf());
            break;
        }
        dir = current.parent();
    }
    Ok(Layers {
        root: root.or(boundary).unwrap_or_else(|| start.to_path_buf()),
        files,
    })
}

fn merged(tables: impl DoubleEndedIterator<Item = toml::Table>) -> toml::Table {
    let mut merged = toml::Table::new();
    for layer in tables.rev() {
        merge(&mut merged, layer, "");
    }
    merged
}

pub(crate) fn load(start: &Path, explicit: Option<&Path>) -> Result<Loaded> {
    let Layers { root, files } = layers(start, explicit)?;
    let Some(origin) = files.first().map(|(origin, _)| origin.clone()) else {
        return Ok(Loaded {
            config: Config::default(),
            root,
        });
    };
    let tables = files
        .into_iter()
        .map(|(_, table)| table)
        .collect::<Result<Vec<_>>>()?;
    let config = Config::from_table(merged(tables.into_iter()), &origin)?;
    crate::child::configure(config.limits);
    Ok(Loaded { config, root })
}

pub(crate) fn schema_settings(
    start: &Path,
    explicit: Option<&Path>,
) -> Result<(crate::schema::SchemaConfig, PathBuf)> {
    let Layers { root, files } = layers(start, explicit)?;
    let tables = merged(files.into_iter().filter_map(|(_, table)| table.ok()));
    let settings = tables
        .get("schema")
        .cloned()
        .and_then(|schema| schema.try_into().ok())
        .unwrap_or_default();
    Ok((settings, root))
}

fn one_line(error: &toml::de::Error) -> String {
    let text = error.to_string();
    let text = text.trim_end();
    match text.rsplit_once("\nin `") {
        Some((message, keys)) if !message.contains('\n') => {
            format!("{message} in [{}]", keys.trim_end_matches('`'))
        }
        _ => text.to_owned(),
    }
}

fn table(text: &str, origin: &Path) -> Result<toml::Table> {
    text.parse::<toml::Table>()
        .with_context(|| format!("invalid config {}", origin.display()))
}

const CONCATENATED: &[&str] = &[
    "overrides",
    "custom",
    "files.exclude",
    "fmt.overrides",
    "schema.mappings",
    "schema.rules",
    "i18n.exclude",
];

fn merge(base: &mut toml::Table, layer: toml::Table, prefix: &str) {
    for (key, value) in layer {
        let path = if prefix.is_empty() {
            key.clone()
        } else {
            format!("{prefix}.{key}")
        };
        if key == "root" && prefix.is_empty() {
            continue;
        }
        match (base.get_mut(&key), value) {
            (Some(toml::Value::Table(existing)), toml::Value::Table(incoming)) => {
                merge(existing, incoming, &path);
            }
            (Some(toml::Value::Array(existing)), toml::Value::Array(incoming))
                if CONCATENATED.contains(&path.as_str()) =>
            {
                existing.extend(incoming);
            }
            (_, value) => {
                drop(base.insert(key, value));
            }
        }
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(untagged)]
pub(crate) enum OneOrMany {
    One(String),
    Many(Vec<String>),
}

pub(crate) fn one_or_many<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<String>, D::Error> {
    Ok(match OneOrMany::deserialize(deserializer)? {
        OneOrMany::One(one) => vec![one],
        OneOrMany::Many(many) => many,
    })
}

pub(crate) fn schema() -> serde_json::Value {
    schemars::schema_for!(Config).to_value()
}

pub(crate) fn schema_text() -> String {
    let mut text = serde_json::to_string_pretty(&schema()).unwrap_or_default();
    text.push('\n');
    text
}

#[cfg(debug_assertions)]
fn schema_agrees(table: &toml::Value, origin: &Path) -> Result<()> {
    use crate::schema::document::{DocumentJson, DocumentNode};
    static VALIDATOR: std::sync::LazyLock<Result<jsonschema::Validator<DocumentJson>, String>> =
        std::sync::LazyLock::new(|| {
            jsonschema::ValidationOptions::<_, DocumentJson>::default()
                .build(&schema())
                .map_err(|e| e.to_string())
        });
    let validator = VALIDATOR
        .as_ref()
        .map_err(|e| anyhow::anyhow!("invalid rasp.toml schema: {e}"))?;
    let instance = crate::schema::zod::toml_to_json(table);
    if let Some(error) = validator
        .iter_errors(DocumentNode::new(&instance, true))
        .next()
    {
        bail!(
            "{} is accepted by the config parser but rejected by `rasp schema` at {}: {error}",
            origin.display(),
            error.instance_path()
        );
    }
    Ok(())
}

pub(crate) fn globset(patterns: &[String]) -> Result<GlobSet> {
    let mut builder = GlobSetBuilder::new();
    for pattern in patterns {
        for glob in exclude_globs(pattern) {
            _ = builder.add(Glob::new(&glob).with_context(|| format!("bad glob `{pattern}`"))?);
        }
    }
    Ok(builder.build()?)
}

pub(crate) fn exclude_globs(pattern: &str) -> Vec<String> {
    let normalized = if pattern.contains('/') || pattern.starts_with("**") {
        pattern.trim_start_matches("./").to_owned()
    } else {
        format!("**/{pattern}")
    };
    if normalized.ends_with("/**") || normalized.contains('*') {
        vec![normalized]
    } else {
        let below = format!("{normalized}/**");
        vec![normalized, below]
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{Config, Preset, RuleSetting};
    use crate::diagnostic::Severity;

    #[test]
    fn config_names_ignore_case_only_where_the_file_system_does() {
        assert!(super::is_config_name("rasp.toml", false));
        assert!(super::is_config_name(".rasp.toml", false));
        assert!(!super::is_config_name("Rasp.toml", false));
        assert!(super::is_config_name("Rasp.toml", true));
        assert!(super::is_config_name(".RASP.TOML", true));
        assert!(!super::is_config_name("rasp.json", true));
    }

    #[test]
    fn parses_levels_tables_and_overrides() {
        let text = r#"
preset = "strict"
[rules]
no-em-dash = "error"
max-lines = { level = "warn", max = 500 }
[[overrides]]
files = ["tests/**"]
rules = { debug-leftovers = "off" }
[[custom]]
id = "no-any"
pattern = "as any"
message = "avoid any"
files = ["*.ts"]
"#;
        let config = Config::parse(text, Path::new("rasp.toml")).unwrap();
        assert_eq!(config.preset, Preset::Strict, "preset");
        assert!(
            matches!(
                config.setting("no-em-dash"),
                Some(RuleSetting::Level(Severity::Error))
            ),
            "level"
        );
        let max = config
            .setting("max-lines")
            .and_then(RuleSetting::options)
            .and_then(|o| o.get("max"))
            .and_then(toml::Value::as_integer);
        assert_eq!(max, Some(500), "option");
        assert_eq!(config.overrides.len(), 1, "override");
        assert_eq!(config.custom.len(), 1, "custom");
        assert!(config.agents.autofix, "autofix defaults on");
        let off = Config::parse("[agents]\nautofix = false", Path::new("x")).unwrap();
        assert!(!off.agents.autofix, "autofix off");
    }

    #[test]
    fn a_level_reads_warning_as_well_as_warn() {
        let text = r#"
[rules]
no-em-dash = "warning"
max-lines = { level = "warning", max = 500 }
[[overrides]]
files = ["tests/**"]
rules = { debug-leftovers = "warning" }
[[custom]]
id = "no-any"
pattern = "as any"
message = "avoid any"
level = "warning"
"#;
        let config = Config::parse(text, Path::new("rasp.toml")).unwrap();
        assert_eq!(
            config.setting("no-em-dash").and_then(RuleSetting::level),
            Some(Severity::Warn)
        );
        assert_eq!(
            config.setting("max-lines").and_then(RuleSetting::level),
            Some(Severity::Warn)
        );
        assert_eq!(
            config.overrides[0]
                .rules
                .get("debug-leftovers")
                .and_then(RuleSetting::level),
            Some(Severity::Warn)
        );
        assert_eq!(config.custom[0].level, Severity::Warn);
    }

    #[test]
    fn a_bare_config_file_name_roots_the_project_in_the_current_directory() {
        let loaded = super::load(Path::new("/"), Some(Path::new("rasp.toml"))).unwrap();
        assert_eq!(loaded.root, Path::new("."));
    }

    #[test]
    fn rejects_unknown_keys_and_bad_patterns() {
        assert!(
            Config::parse("nope = 1", Path::new("x")).is_err(),
            "unknown key"
        );
        let bad = "[[custom]]\nid='x'\npattern='('\nmessage='m'";
        assert!(Config::parse(bad, Path::new("x")).is_err(), "bad regex");
    }
}
