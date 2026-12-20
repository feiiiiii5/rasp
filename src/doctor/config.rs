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

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub(crate) struct DoctorConfig {
    #[serde(default)]
    pub(crate) packs: Option<Vec<String>>,
    #[serde(default)]
    pub(crate) rules: BTreeMap<String, Severity>,
    #[serde(default)]
    pub(crate) fail_on: Option<FailOn>,
    #[serde(default)]
    #[schemars(range(max = 100))]
    pub(crate) min_score: Option<u8>,
}
