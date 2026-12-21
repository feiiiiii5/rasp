use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::Deserialize;

use crate::diagnostic::Severity;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, JsonSchema, clap::ValueEnum)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum FailOn {
    #[default]
    Error,
    Warn,
    None,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub(crate) struct UrlPack {
    pub(crate) url: String,
    #[serde(default)]
    pub(crate) token_env: Option<String>,
    #[serde(default)]
    pub(crate) key: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(untagged)]
pub(crate) enum PackEntry {
    Spec(String),
    Url(UrlPack),
}

impl PackEntry {
    pub(crate) fn spec(&self) -> &str {
        match self {
            Self::Spec(spec) => spec,
            Self::Url(pack) => &pack.url,
        }
    }

    pub(crate) const fn options(&self) -> Option<&UrlPack> {
        match self {
            Self::Spec(_) => None,
            Self::Url(pack) => Some(pack),
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub(crate) struct DoctorConfig {
    #[serde(default)]
    pub(crate) packs: Option<Vec<PackEntry>>,
    #[serde(default)]
    pub(crate) rules: BTreeMap<String, Severity>,
    #[serde(default)]
    pub(crate) fail_on: Option<FailOn>,
    #[serde(default)]
    #[schemars(range(max = 100))]
    pub(crate) min_score: Option<u8>,
}
