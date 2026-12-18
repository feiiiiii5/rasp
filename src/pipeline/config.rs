use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize};

use crate::config::one_or_many;

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize, JsonSchema,
)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Step {
    Check,
    Lint,
    Fmt,
    Spell,
    Loc,
    Env,
    Schema,
    Audit,
}

impl Step {
    pub(crate) const ALL: [Self; 8] = [
        Self::Check,
        Self::Lint,
        Self::Fmt,
        Self::Spell,
        Self::Loc,
        Self::Env,
        Self::Schema,
        Self::Audit,
    ];

    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Check => "check",
            Self::Lint => "lint",
            Self::Fmt => "fmt",
            Self::Spell => "spell",
            Self::Loc => "loc",
            Self::Env => "env",
            Self::Schema => "schema",
            Self::Audit => "audit",
        }
    }

    pub(crate) fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|step| step.name() == name)
    }

    pub(crate) const fn description(self) -> &'static str {
        match self {
            Self::Check => "rasp check",
            Self::Lint => "rasp lint",
            Self::Fmt => "rasp fmt --check",
            Self::Spell => "rasp spell",
            Self::Loc => "rasp loc",
            Self::Env => "rasp env check",
            Self::Schema => "rasp schema validate",
            Self::Audit => "rasp audit web",
        }
    }

    pub(crate) const fn honors_affected(self) -> bool {
        matches!(self, Self::Check | Self::Lint | Self::Fmt | Self::Spell)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(untagged)]
pub(crate) enum Workspaces {
    All(bool),
    Only(Vec<String>),
}

#[derive(Debug, Clone, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Task {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) run: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) step: Option<Step>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) args: Vec<String>,
    #[serde(
        default,
        deserialize_with = "one_or_many",
        skip_serializing_if = "Vec::is_empty"
    )]
    #[schemars(with = "crate::config::OneOrMany")]
    pub(crate) deps: Vec<String>,
    #[serde(
        default,
        deserialize_with = "maybe_one_or_many",
        skip_serializing_if = "Option::is_none"
    )]
    #[schemars(with = "Option<crate::config::OneOrMany>")]
    pub(crate) inputs: Option<Vec<String>>,
    #[serde(
        default,
        deserialize_with = "one_or_many",
        skip_serializing_if = "Vec::is_empty"
    )]
    #[schemars(with = "crate::config::OneOrMany")]
    pub(crate) outputs: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) cache: Option<bool>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) env: BTreeMap<String, String>,
    #[serde(
        default,
        deserialize_with = "one_or_many",
        skip_serializing_if = "Vec::is_empty"
    )]
    #[schemars(with = "crate::config::OneOrMany")]
    pub(crate) pass_env: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) cwd: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) workspaces: Option<Workspaces>,
}

impl Task {
    pub(crate) fn builtin(step: Step) -> Self {
        Self {
            step: Some(step),
            ..Self::default()
        }
    }

    pub(crate) const fn per_package(&self) -> bool {
        match &self.workspaces {
            None | Some(Workspaces::All(false)) => false,
            Some(Workspaces::All(true) | Workspaces::Only(_)) => true,
        }
    }

    pub(crate) fn command_label(&self) -> String {
        if let Some(run) = &self.run {
            return run.lines().next().unwrap_or_default().trim().to_owned();
        }
        if let Some(step) = self.step {
            let mut label = step.description().to_owned();
            for arg in &self.args {
                label.push(' ');
                label.push_str(arg);
            }
            return label;
        }
        String::new()
    }
}

#[derive(Debug, Clone, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Pipeline {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) description: Option<String>,
    #[schemars(with = "Option<Vec<String>>", length(min = 1))]
    pub(crate) tasks: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 1))]
    pub(crate) parallel: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) fail_fast: Option<bool>,
}

pub(crate) const DEFAULT_PIPELINE: &str = "ci";

pub(crate) fn default_ci() -> Pipeline {
    Pipeline {
        description: Some(
            "The default CI pipeline: rasp check, rasp fmt --check and rasp lint".to_owned(),
        ),
        tasks: vec!["check".to_owned(), "fmt".to_owned(), "lint".to_owned()],
        parallel: None,
        fail_fast: Some(false),
    }
}

fn maybe_one_or_many<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Vec<String>>, D::Error> {
    one_or_many(deserializer).map(Some)
}
