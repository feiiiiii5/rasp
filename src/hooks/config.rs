use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::config::one_or_many;

use crate::diagnostic::Severity;

pub(crate) type Hooks = BTreeMap<String, HookConfig>;

pub(crate) const GIT_HOOKS: &[&str] = &[
    "applypatch-msg",
    "pre-applypatch",
    "post-applypatch",
    "pre-commit",
    "pre-merge-commit",
    "prepare-commit-msg",
    "commit-msg",
    "post-commit",
    "pre-rebase",
    "post-checkout",
    "post-merge",
    "pre-push",
    "pre-receive",
    "update",
    "proc-receive",
    "post-receive",
    "post-update",
    "reference-transaction",
    "push-to-checkout",
    "pre-auto-gc",
    "post-rewrite",
    "sendemail-validate",
    "fsmonitor-watchman",
    "p4-changelist",
    "p4-prepare-changelist",
    "p4-post-changelist",
    "p4-pre-submit",
    "post-index-change",
];

#[derive(Debug, Clone, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct HookConfig {
    #[serde(default, skip_serializing_if = "is_false")]
    pub(crate) parallel: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) fail_fast: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) stash_unstaged: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) stage_fixed: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) conventional: Option<Conventional>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) em_dash: Option<Severity>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) ai_attribution: Option<Severity>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) ai_attribution_allow: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) commands: Vec<HookCommand>,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(untagged)]
pub(crate) enum Conventional {
    Enabled(bool),
    Rules(ConventionalRules),
}

#[derive(Debug, Clone, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct ConventionalRules {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) types: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) scopes: Vec<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub(crate) require_scope: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) max_subject: Option<usize>,
}

impl Conventional {
    pub(crate) fn rules(&self) -> Option<ConventionalRules> {
        match self {
            Self::Enabled(false) => None,
            Self::Enabled(true) => Some(ConventionalRules::default()),
            Self::Rules(rules) => Some(rules.clone()),
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct HookCommand {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) name: Option<String>,
    pub(crate) run: String,
    #[serde(
        default,
        deserialize_with = "one_or_many",
        skip_serializing_if = "Vec::is_empty"
    )]
    #[schemars(with = "crate::config::OneOrMany")]
    pub(crate) glob: Vec<String>,
    #[serde(
        default,
        deserialize_with = "one_or_many",
        skip_serializing_if = "Vec::is_empty"
    )]
    #[schemars(with = "crate::config::OneOrMany")]
    pub(crate) exclude: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) regex: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) exclude_regex: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) root: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) env: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) stage_fixed: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) skip: Option<Skip>,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(untagged)]
pub(crate) enum Skip {
    Always(bool),
    When(Vec<SkipWhen>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub(crate) enum SkipWhen {
    Merge,
    Rebase,
}

impl HookCommand {
    pub(crate) fn label(&self, index: usize) -> String {
        self.name.clone().unwrap_or_else(|| {
            let first = self.run.lines().next().unwrap_or_default().trim();
            if first.is_empty() {
                format!("command {}", index + 1)
            } else {
                first.chars().take(48).collect()
            }
        })
    }
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde passes a reference"
)]
const fn is_false(value: &bool) -> bool {
    !*value
}
