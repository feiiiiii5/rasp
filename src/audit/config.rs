use std::collections::BTreeMap;

use anyhow::{Result, anyhow, bail};
use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Deserializer};

#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Deserialize,
    serde::Serialize,
    clap::ValueEnum,
    JsonSchema,
)]
#[serde(rename_all = "lowercase")]
pub(crate) enum FormFactor {
    Mobile,
    Desktop,
}

impl FormFactor {
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Mobile => "mobile",
            Self::Desktop => "desktop",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub(crate) struct Bytes(pub(crate) u64);

impl<'de> Deserialize<'de> for Bytes {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Raw {
            Number(u64),
            Text(String),
        }
        match Raw::deserialize(deserializer)? {
            Raw::Number(value) => Ok(Self(value)),
            Raw::Text(text) => parse_size(&text).map_err(serde::de::Error::custom),
        }
    }
}

impl JsonSchema for Bytes {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "Bytes".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "anyOf": [
                { "type": "integer", "minimum": 0 },
                {
                    "type": "string",
                    "pattern": r"^\s*([0-9]+\.?[0-9]*|\.[0-9]+)\s*([bB]|[kKmMgG]([iI]?[bB])?)?\s*$"
                }
            ]
        })
    }
}

pub(crate) fn parse_size(text: &str) -> Result<Bytes> {
    let trimmed = text.trim();
    let split = trimmed
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .unwrap_or(trimmed.len());
    let (number, unit) = trimmed.split_at(split);
    let value: f64 = number.parse().map_err(|_| {
        anyhow!("`{text}` is not a size; write it like 300, \"150 KB\" or \"1.5 MB\"")
    })?;
    let factor: f64 = match unit.trim().to_ascii_lowercase().as_str() {
        "" | "b" => 1.0,
        "kb" | "kib" | "k" => 1024.0,
        "mb" | "mib" | "m" => 1024.0 * 1024.0,
        "gb" | "gib" | "g" => 1024.0 * 1024.0 * 1024.0,
        other => bail!("unknown size unit `{other}` in `{text}`; use B, KB, MB or GB"),
    };
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "sizes are positive and far below u64::MAX"
    )]
    Ok(Bytes((value * factor).round() as u64))
}

#[derive(Debug, Clone, Copy, Default, Deserialize, PartialEq, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct ResourceBudget {
    pub(crate) size: Option<Bytes>,
    pub(crate) count: Option<u64>,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub(crate) struct Budgets {
    pub(crate) performance: Option<f64>,
    pub(crate) accessibility: Option<f64>,
    pub(crate) best_practices: Option<f64>,
    pub(crate) seo: Option<f64>,
    pub(crate) lcp: Option<f64>,
    pub(crate) cls: Option<f64>,
    pub(crate) inp: Option<f64>,
    pub(crate) tbt: Option<f64>,
    pub(crate) fcp: Option<f64>,
    pub(crate) si: Option<f64>,
    #[serde(default)]
    pub(crate) resources: BTreeMap<String, ResourceBudget>,
    pub(crate) mobile: Option<Box<Self>>,
    pub(crate) desktop: Option<Box<Self>>,
}

pub(crate) const CATEGORIES: [&str; 4] = ["performance", "accessibility", "best-practices", "seo"];
pub(crate) const METRICS: [&str; 6] = ["lcp", "cls", "inp", "tbt", "fcp", "si"];
pub(crate) const RESOURCE_TYPES: [&str; 9] = [
    "total",
    "document",
    "script",
    "stylesheet",
    "image",
    "media",
    "font",
    "other",
    "third-party",
];

impl Budgets {
    pub(crate) fn category(&self, name: &str) -> Option<f64> {
        match name {
            "performance" => self.performance,
            "accessibility" => self.accessibility,
            "best-practices" => self.best_practices,
            "seo" => self.seo,
            _ => None,
        }
    }

    pub(crate) fn metric(&self, name: &str) -> Option<f64> {
        match name {
            "lcp" => self.lcp,
            "cls" => self.cls,
            "inp" => self.inp,
            "tbt" => self.tbt,
            "fcp" => self.fcp,
            "si" => self.si,
            _ => None,
        }
    }

    pub(crate) fn for_form_factor(&self, form_factor: FormFactor) -> Self {
        let specific = match form_factor {
            FormFactor::Mobile => self.mobile.as_deref(),
            FormFactor::Desktop => self.desktop.as_deref(),
        };
        let mut merged = Self {
            mobile: None,
            desktop: None,
            ..self.clone()
        };
        let Some(over) = specific else {
            return merged;
        };
        merged.performance = over.performance.or(merged.performance);
        merged.accessibility = over.accessibility.or(merged.accessibility);
        merged.best_practices = over.best_practices.or(merged.best_practices);
        merged.seo = over.seo.or(merged.seo);
        merged.lcp = over.lcp.or(merged.lcp);
        merged.cls = over.cls.or(merged.cls);
        merged.inp = over.inp.or(merged.inp);
        merged.tbt = over.tbt.or(merged.tbt);
        merged.fcp = over.fcp.or(merged.fcp);
        merged.si = over.si.or(merged.si);
        for (kind, budget) in &over.resources {
            _ = merged.resources.insert(kind.clone(), *budget);
        }
        merged
    }

    pub(crate) fn validate(&self) -> Result<()> {
        for kind in self.resources.keys() {
            if !RESOURCE_TYPES.contains(&kind.as_str()) {
                bail!(
                    "unknown resource type `{kind}` in [audit.web.budgets.resources]; use one of {}",
                    RESOURCE_TYPES.join(", ")
                );
            }
        }
        for name in CATEGORIES {
            if let Some(score) = self.category(name)
                && !(0.0..=1.0).contains(&score)
            {
                bail!("budget `{name}` must be a score between 0 and 1, got {score}");
            }
        }
        for nested in [&self.mobile, &self.desktop].into_iter().flatten() {
            nested.validate()?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, Deserialize, PartialEq, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Regression {
    #[serde(default = "default_score_drop")]
    pub(crate) score: f64,
    #[serde(default = "default_metric_growth")]
    pub(crate) metric: f64,
}

impl Default for Regression {
    fn default() -> Self {
        Self {
            score: default_score_drop(),
            metric: default_metric_growth(),
        }
    }
}

const fn default_score_drop() -> f64 {
    0.05
}

const fn default_metric_growth() -> f64 {
    0.1
}

#[derive(Debug, Clone, Deserialize, PartialEq, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub(crate) struct StaticLimits {
    #[serde(default = "default_image")]
    pub(crate) image: Bytes,
    #[serde(default = "default_script")]
    pub(crate) script: Bytes,
    #[serde(default = "default_stylesheet")]
    pub(crate) stylesheet: Bytes,
    #[serde(default = "default_font")]
    pub(crate) font: Bytes,
    #[serde(default = "default_other")]
    pub(crate) other: Bytes,
    #[serde(default = "default_blocking_css")]
    pub(crate) blocking_css: Bytes,
}

impl Default for StaticLimits {
    fn default() -> Self {
        Self {
            image: default_image(),
            script: default_script(),
            stylesheet: default_stylesheet(),
            font: default_font(),
            other: default_other(),
            blocking_css: default_blocking_css(),
        }
    }
}

const fn default_image() -> Bytes {
    Bytes(250 * 1024)
}
const fn default_script() -> Bytes {
    Bytes(300 * 1024)
}
const fn default_stylesheet() -> Bytes {
    Bytes(100 * 1024)
}
const fn default_font() -> Bytes {
    Bytes(150 * 1024)
}
const fn default_other() -> Bytes {
    Bytes(1024 * 1024)
}
const fn default_blocking_css() -> Bytes {
    Bytes(50 * 1024)
}

#[derive(Debug, Clone, Deserialize, PartialEq, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct StaticConfig {
    #[serde(default = "default_true")]
    pub(crate) enabled: bool,
    #[serde(default)]
    pub(crate) limits: StaticLimits,
    #[serde(default)]
    pub(crate) rules: BTreeMap<String, crate::diagnostic::Severity>,
    #[serde(default)]
    pub(crate) exclude: Vec<String>,
}

impl Default for StaticConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            limits: StaticLimits::default(),
            rules: BTreeMap::new(),
            exclude: Vec::new(),
        }
    }
}

const fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub(crate) enum ChromeSource {
    #[default]
    Auto,
    Managed,
    System,
    #[serde(untagged)]
    Path(String),
}

#[derive(Debug, Clone, Deserialize, PartialEq, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub(crate) struct WebConfig {
    #[serde(default)]
    pub(crate) urls: Vec<String>,
    pub(crate) dir: Option<String>,
    #[serde(default)]
    pub(crate) pages: Vec<String>,
    #[serde(default = "default_runs")]
    pub(crate) runs: usize,
    #[serde(default = "default_form_factors")]
    pub(crate) form_factors: Vec<FormFactor>,
    #[serde(default)]
    pub(crate) chrome: ChromeSource,
    pub(crate) baseline: Option<String>,
    pub(crate) output: Option<String>,
    #[serde(default)]
    pub(crate) budgets: Budgets,
    #[serde(default)]
    pub(crate) regression: Regression,
    #[serde(default, rename = "static")]
    pub(crate) static_audit: StaticConfig,
}

impl Default for WebConfig {
    fn default() -> Self {
        Self {
            urls: Vec::new(),
            dir: None,
            pages: Vec::new(),
            runs: default_runs(),
            form_factors: default_form_factors(),
            chrome: ChromeSource::Auto,
            baseline: None,
            output: None,
            budgets: Budgets::default(),
            regression: Regression::default(),
            static_audit: StaticConfig::default(),
        }
    }
}

const fn default_runs() -> usize {
    3
}

fn default_form_factors() -> Vec<FormFactor> {
    vec![FormFactor::Mobile, FormFactor::Desktop]
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct AuditConfig {
    #[serde(default)]
    pub(crate) web: WebConfig,
}

#[cfg(test)]
mod tests {
    use super::{AuditConfig, Bytes, ChromeSource, FormFactor, parse_size};

    #[test]
    fn sizes_accept_numbers_and_units() {
        assert_eq!(parse_size("300").unwrap(), Bytes(300), "plain");
        assert_eq!(parse_size("150 KB").unwrap(), Bytes(150 * 1024), "kb");
        assert_eq!(parse_size("1.5MB").unwrap(), Bytes(1_572_864), "mb");
        assert_eq!(parse_size("1gb").unwrap(), Bytes(1 << 30), "gb");
        assert!(parse_size("3 parsecs").is_err(), "unit");
    }

    #[test]
    fn full_table_parses_with_form_factor_overrides() {
        let config: AuditConfig = toml::from_str(
            r#"
            [web]
            dir = "site/dist"
            pages = ["/", "/docs/"]
            runs = 5
            form-factors = ["desktop"]
            chrome = "/opt/chrome"
            [web.budgets]
            performance = 0.9
            lcp = 2500
            [web.budgets.resources]
            script = { size = "200 KB", count = 10 }
            [web.budgets.mobile]
            performance = 0.8
            [web.static.rules]
            image-dimensions = "off"
            "#,
        )
        .unwrap();
        let web = config.web;
        assert_eq!(web.runs, 5, "runs");
        assert_eq!(web.form_factors, vec![FormFactor::Desktop], "form factors");
        assert_eq!(
            web.chrome,
            ChromeSource::Path("/opt/chrome".to_owned()),
            "chrome"
        );
        let mobile = web.budgets.for_form_factor(FormFactor::Mobile);
        assert_eq!(mobile.performance, Some(0.8), "override");
        assert_eq!(mobile.lcp, Some(2500.0), "inherited");
        assert_eq!(
            mobile.resources["script"].size,
            Some(Bytes(200 * 1024)),
            "resource"
        );
        assert_eq!(
            web.budgets.for_form_factor(FormFactor::Desktop).performance,
            Some(0.9),
            "base"
        );
        web.budgets.validate().unwrap();
    }

    #[test]
    fn unknown_resource_types_are_rejected() {
        let config: AuditConfig =
            toml::from_str("[web.budgets.resources]\nscripts = { count = 1 }\n").unwrap();
        assert!(config.web.budgets.validate().is_err(), "typo");
    }
}
