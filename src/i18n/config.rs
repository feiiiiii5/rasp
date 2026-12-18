use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::Deserialize;

use crate::diagnostic::Severity;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
pub(crate) enum KeyStyle {
    #[serde(rename = "camelCase")]
    Camel,
    #[serde(rename = "PascalCase")]
    Pascal,
    #[serde(rename = "snake_case")]
    Snake,
    #[serde(rename = "kebab-case")]
    Kebab,
    #[serde(rename = "SCREAMING_SNAKE_CASE")]
    Screaming,
}

impl KeyStyle {
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Camel => "camelCase",
            Self::Pascal => "PascalCase",
            Self::Snake => "snake_case",
            Self::Kebab => "kebab-case",
            Self::Screaming => "SCREAMING_SNAKE_CASE",
        }
    }

    pub(crate) fn matches(self, segment: &str) -> bool {
        let mut chars = segment.chars();
        let Some(first) = chars.next() else {
            return false;
        };
        let rest = chars.as_str();
        match self {
            Self::Camel => {
                first.is_ascii_lowercase() && rest.chars().all(|c| c.is_ascii_alphanumeric())
            }
            Self::Pascal => {
                first.is_ascii_uppercase() && rest.chars().all(|c| c.is_ascii_alphanumeric())
            }
            Self::Snake => {
                first.is_ascii_lowercase()
                    && rest
                        .chars()
                        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
            }
            Self::Kebab => {
                first.is_ascii_lowercase()
                    && rest
                        .chars()
                        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
            }
            Self::Screaming => {
                first.is_ascii_uppercase()
                    && rest
                        .chars()
                        .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
            }
        }
    }

    pub(crate) fn render(self, words: &[String]) -> String {
        let cap = |w: &str| {
            let mut c = w.chars();
            c.next()
                .map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
        };
        match self {
            Self::Camel => words
                .iter()
                .enumerate()
                .map(|(i, w)| if i == 0 { w.clone() } else { cap(w) })
                .collect(),
            Self::Pascal => words.iter().map(|w| cap(w)).collect(),
            Self::Snake => words.join("_"),
            Self::Kebab => words.join("-"),
            Self::Screaming => words.join("_").to_ascii_uppercase(),
        }
    }
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub(crate) struct Usage {
    #[serde(default = "yes")]
    pub(crate) enabled: bool,
    #[serde(default)]
    pub(crate) include: Vec<String>,
    #[serde(default)]
    pub(crate) functions: Vec<String>,
    #[serde(default)]
    pub(crate) ignore_unused: Vec<String>,
}

impl Default for Usage {
    fn default() -> Self {
        Self {
            enabled: true,
            include: Vec::new(),
            functions: Vec::new(),
            ignore_unused: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub(crate) struct Extract {
    pub(crate) function: Option<String>,
    #[serde(default)]
    pub(crate) attributes: Vec<String>,
    pub(crate) key_style: Option<KeyStyle>,
    #[serde(default)]
    pub(crate) ignore: Vec<String>,
    #[serde(default)]
    pub(crate) ignore_text: Vec<String>,
    pub(crate) catalog: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub(crate) struct AgentDef {
    #[schemars(with = "Option<Vec<String>>")]
    pub(crate) command: Vec<String>,
    #[serde(default)]
    pub(crate) stdin: bool,
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub(crate) struct Translate {
    pub(crate) agent: Option<String>,
    #[serde(default)]
    pub(crate) glossary: BTreeMap<String, String>,
    pub(crate) glossary_file: Option<String>,
    pub(crate) instructions: Option<String>,
    pub(crate) batch_size: Option<usize>,
    #[serde(default)]
    pub(crate) agents: BTreeMap<String, AgentDef>,
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub(crate) struct I18nConfig {
    pub(crate) source: Option<String>,
    #[serde(default)]
    pub(crate) locales: Vec<String>,
    #[serde(default)]
    pub(crate) paths: Vec<String>,
    #[serde(default)]
    pub(crate) exclude: Vec<String>,
    pub(crate) key_separator: Option<String>,
    #[serde(default)]
    pub(crate) allow_untranslated: Vec<String>,
    #[serde(default)]
    pub(crate) allow_untranslated_keys: Vec<String>,
    pub(crate) key_style: Option<KeyStyle>,
    pub(crate) key_pattern: Option<String>,
    #[serde(default)]
    pub(crate) usage: Usage,
    #[serde(default)]
    pub(crate) rules: BTreeMap<String, Severity>,
    #[serde(default)]
    pub(crate) extract: Extract,
    #[serde(default)]
    pub(crate) translate: Translate,
}

const fn yes() -> bool {
    true
}

impl I18nConfig {
    pub(crate) fn separator(&self) -> &str {
        self.key_separator.as_deref().unwrap_or(".")
    }
}
