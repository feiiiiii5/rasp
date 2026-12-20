use std::path::{Path, PathBuf};

use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::Deserialize;

use super::language::Lang;

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub(crate) enum SortBy {
    Files,
    Lines,
    Blanks,
    Code,
    Comments,
}

impl<'de> Deserialize<'de> for SortBy {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        <Self as clap::ValueEnum>::from_str(&text, true)
            .map_err(|_| serde::de::Error::custom(format!("Unsupported sorting option: {text}")))
    }
}

impl JsonSchema for SortBy {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "SortBy".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        let names: Vec<String> = <Self as clap::ValueEnum>::value_variants()
            .iter()
            .filter_map(clap::ValueEnum::to_possible_value)
            .map(|value| {
                value
                    .get_name()
                    .chars()
                    .flat_map(|c| ['[', c.to_ascii_lowercase(), c.to_ascii_uppercase(), ']'])
                    .collect()
            })
            .collect();
        json_schema!({ "type": "string", "pattern": format!("^({})$", names.join("|")) })
    }
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct LocConfig {
    pub(crate) columns: Option<usize>,
    pub(crate) hidden: Option<bool>,
    pub(crate) no_ignore: Option<bool>,
    pub(crate) no_ignore_parent: Option<bool>,
    pub(crate) no_ignore_dot: Option<bool>,
    pub(crate) no_ignore_vcs: Option<bool>,
    pub(crate) treat_doc_strings_as_comments: Option<bool>,
    pub(crate) sort: Option<SortBy>,
    pub(crate) types: Option<Vec<Lang>>,
    #[serde(default)]
    pub(crate) exclude: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
struct TokeiConfig {
    columns: Option<usize>,
    hidden: Option<bool>,
    no_ignore: Option<bool>,
    no_ignore_parent: Option<bool>,
    no_ignore_dot: Option<bool>,
    no_ignore_vcs: Option<bool>,
    treat_doc_strings_as_comments: Option<bool>,
    sort: Option<SortBy>,
    types: Option<Vec<Lang>>,
}

fn read_tokei(dir: Option<PathBuf>) -> TokeiConfig {
    dir.and_then(|base| {
        crate::engine::read_text(base.join("tokei.toml"))
            .or_else(|_| crate::engine::read_text(base.join(".tokeirc")))
            .ok()
    })
    .and_then(|text| toml::from_str(&text).ok())
    .unwrap_or_default()
}

fn config_dir() -> Option<PathBuf> {
    if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from)
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| home_dir().map(|home| home.join(".config")))
    }
}

fn home_dir() -> Option<PathBuf> {
    std::env::home_dir()
}

pub(crate) fn resolve(cwd: &Path, rasp: LocConfig) -> LocConfig {
    let layers = [
        read_tokei(Some(cwd.to_path_buf())),
        read_tokei(home_dir()),
        read_tokei(config_dir()),
    ];
    let mut merged = rasp;
    for layer in layers {
        merged.columns = merged.columns.or(layer.columns);
        merged.hidden = merged.hidden.or(layer.hidden);
        merged.no_ignore = merged.no_ignore.or(layer.no_ignore);
        merged.no_ignore_parent = merged.no_ignore_parent.or(layer.no_ignore_parent);
        merged.no_ignore_dot = merged.no_ignore_dot.or(layer.no_ignore_dot);
        merged.no_ignore_vcs = merged.no_ignore_vcs.or(layer.no_ignore_vcs);
        merged.treat_doc_strings_as_comments = merged
            .treat_doc_strings_as_comments
            .or(layer.treat_doc_strings_as_comments);
        merged.sort = merged.sort.or(layer.sort);
        merged.types = merged.types.or(layer.types);
    }
    merged
}
