use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use globset::{Glob, GlobSet, GlobSetBuilder};
use serde::Deserialize;

use crate::diagnostic::Severity;

pub(crate) const FILE_NAMES: [&str; 2] = ["rasp.toml", ".rasp.toml"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Preset {
    #[default]
    Recommended,
    Strict,
    None,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub(crate) enum RuleSetting {
    Level(Severity),
    Table(RuleTable),
}

#[derive(Debug, Clone, Default, Deserialize)]
pub(crate) struct RuleTable {
    pub(crate) level: Option<Severity>,
    #[serde(flatten)]
    pub(crate) options: toml::Table,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Files {
    #[serde(default)]
    pub(crate) exclude: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Override {
    pub(crate) files: Vec<String>,
    #[serde(default)]
    pub(crate) rules: BTreeMap<String, RuleSetting>,
}

#[derive(Debug, Clone, Deserialize)]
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

#[derive(Debug, Clone, Copy, Deserialize)]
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum QuoteStyle {
    Double,
    Single,
}

#[derive(Debug, Clone, Copy, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FmtSettings {
    pub(crate) line_width: Option<u16>,
    pub(crate) indent_width: Option<u8>,
    pub(crate) use_tabs: Option<bool>,
    pub(crate) quote_style: Option<QuoteStyle>,
}

impl FmtSettings {
    const fn or(self, fallback: Self) -> Self {
        Self {
            line_width: match self.line_width {
                Some(v) => Some(v),
                None => fallback.line_width,
            },
            indent_width: match self.indent_width {
                Some(v) => Some(v),
                None => fallback.indent_width,
            },
            use_tabs: match self.use_tabs {
                Some(v) => Some(v),
                None => fallback.use_tabs,
            },
            quote_style: match self.quote_style {
                Some(v) => Some(v),
                None => fallback.quote_style,
            },
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FmtConfig {
    pub(crate) line_width: Option<u16>,
    pub(crate) indent_width: Option<u8>,
    pub(crate) use_tabs: Option<bool>,
    pub(crate) quote_style: Option<QuoteStyle>,
    #[serde(default)]
    pub(crate) python: FmtSettings,
    #[serde(default)]
    pub(crate) javascript: FmtSettings,
    #[serde(default)]
    pub(crate) json: FmtSettings,
    #[serde(default)]
    pub(crate) markdown: FmtSettings,
    #[serde(default)]
    pub(crate) css: FmtSettings,
    #[serde(default)]
    pub(crate) html: FmtSettings,
    #[serde(default)]
    pub(crate) yaml: FmtSettings,
    #[serde(default)]
    pub(crate) toml: FmtSettings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FmtStyle {
    pub(crate) line_width: u16,
    pub(crate) indent_width: u8,
    pub(crate) use_tabs: bool,
    pub(crate) quote_style: QuoteStyle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FmtSection {
    Python,
    JavaScript,
    Json,
    Markdown,
    Css,
    Html,
    Yaml,
    Toml,
}

impl FmtConfig {
    pub(crate) const fn style(&self, section: FmtSection) -> FmtStyle {
        let (specific, line_width, indent_width) = match section {
            FmtSection::Python => (self.python, 88, 4),
            FmtSection::JavaScript => (self.javascript, 80, 2),
            FmtSection::Json => (self.json, 80, 2),
            FmtSection::Markdown => (self.markdown, 80, 2),
            FmtSection::Css => (self.css, 80, 2),
            FmtSection::Html => (self.html, 80, 2),
            FmtSection::Yaml => (self.yaml, 80, 2),
            FmtSection::Toml => (self.toml, 80, 2),
        };
        let global = FmtSettings {
            line_width: self.line_width,
            indent_width: self.indent_width,
            use_tabs: self.use_tabs,
            quote_style: self.quote_style,
        };
        let merged = specific.or(global);
        FmtStyle {
            line_width: match merged.line_width {
                Some(v) => v,
                None => line_width,
            },
            indent_width: match merged.indent_width {
                Some(v) => v,
                None => indent_width,
            },
            use_tabs: matches!(merged.use_tabs, Some(true)),
            quote_style: match merged.quote_style {
                Some(v) => v,
                None => QuoteStyle::Double,
            },
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Config {
    #[serde(rename = "$schema", default)]
    _schema: Option<String>,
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
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct LintConfig {
    #[serde(default)]
    pub(crate) python: toml::Table,
}

#[derive(Debug)]
pub(crate) struct Loaded {
    pub(crate) config: Config,
    pub(crate) root: PathBuf,
}

impl Config {
    pub(crate) fn parse(text: &str, origin: &Path) -> Result<Self> {
        let config: Self =
            toml::from_str(text).with_context(|| format!("invalid config {}", origin.display()))?;
        for custom in &config.custom {
            if regex::Regex::new(&custom.pattern).is_err() {
                bail!("custom rule `{}` has an invalid pattern", custom.id);
            }
        }
        Ok(config)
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

pub(crate) fn load(start: &Path, explicit: Option<&Path>) -> Result<Loaded> {
    if let Some(path) = explicit {
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("cannot read {}", path.display()))?;
        let root = path
            .parent()
            .map_or_else(|| start.to_path_buf(), Path::to_path_buf);
        return Ok(Loaded {
            config: Config::parse(&text, path)?,
            root,
        });
    }
    let mut dir = Some(start);
    while let Some(current) = dir {
        for name in FILE_NAMES {
            let candidate = current.join(name);
            if candidate.is_file() {
                let text = std::fs::read_to_string(&candidate)
                    .with_context(|| format!("cannot read {}", candidate.display()))?;
                return Ok(Loaded {
                    config: Config::parse(&text, &candidate)?,
                    root: current.to_path_buf(),
                });
            }
        }
        if current.join(".git").exists() {
            return Ok(Loaded {
                config: Config::default(),
                root: current.to_path_buf(),
            });
        }
        dir = current.parent();
    }
    Ok(Loaded {
        config: Config::default(),
        root: start.to_path_buf(),
    })
}

pub(crate) fn globset(patterns: &[String]) -> Result<GlobSet> {
    let mut builder = GlobSetBuilder::new();
    for pattern in patterns {
        let normalized = if pattern.contains('/') || pattern.starts_with("**") {
            pattern.trim_start_matches("./").to_owned()
        } else {
            format!("**/{pattern}")
        };
        _ = builder.add(Glob::new(&normalized).with_context(|| format!("bad glob `{pattern}`"))?);
        if !normalized.ends_with("/**") && !normalized.contains('*') {
            _ = builder.add(Glob::new(&format!("{normalized}/**"))?);
        }
    }
    Ok(builder.build()?)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{Config, Preset, RuleSetting};
    use crate::diagnostic::Severity;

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
    fn rejects_unknown_keys_and_bad_patterns() {
        assert!(
            Config::parse("nope = 1", Path::new("x")).is_err(),
            "unknown key"
        );
        let bad = "[[custom]]\nid='x'\npattern='('\nmessage='m'";
        assert!(Config::parse(bad, Path::new("x")).is_err(), "bad regex");
    }
}
