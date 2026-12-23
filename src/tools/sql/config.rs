use std::path::Path;
use std::str::FromStr as _;

use anyhow::{Result, anyhow, bail};
use hashbrown::HashMap;
use sqruff_lib::core::config::{ConfigLoader, FluffConfig, Value};
use sqruff_lib::utils::reflow::config::LinePositionConfig;
use sqruff_lib_core::dialects::init::DialectKind;
use sqruff_lib_core::dialects::syntax::SyntaxKind;

pub(super) type Settings = HashMap<String, Value>;

pub(super) fn settings(path: &Path) -> Result<Settings> {
    let settings = ConfigLoader
        .try_load_config_up_to_path(path, None, false)
        .map_err(|error| anyhow!("{}", error.value))?;
    check(&settings)?;
    Ok(settings)
}

pub(super) fn core<'a>(settings: &'a Settings, key: &str) -> Option<&'a Value> {
    settings.get("core")?.as_map()?.get(key)
}

const STARTS: &[&str] = &["-- sqlfluff:", "-- sqruff:"];

fn directives(text: &str) -> impl Iterator<Item = &str> {
    text.lines().filter_map(|line| {
        STARTS
            .iter()
            .find_map(|start| line.trim().strip_prefix(start))
    })
}

pub(super) fn has_inline(text: &str) -> bool {
    STARTS
        .iter()
        .any(|start| memchr::memmem::find(text.as_bytes(), start.as_bytes()).is_some())
        && directives(text).next().is_some()
}

pub(super) fn with_inline(settings: Settings, text: &str) -> Result<FluffConfig> {
    let mut config = FluffConfig::new(settings, None, None);
    for directive in directives(text) {
        let mut path: Vec<_> = directive.split(':').map(str::trim).collect();
        let value = path.pop().unwrap_or_default();
        if path.len() == 1 {
            path.insert(0, "core");
        }
        let Some((last, sections)) = path.split_last() else {
            continue;
        };
        let mut known = Some(&config.raw);
        for section in sections {
            known = match known.and_then(|known| known.get(*section)) {
                Some(Value::Map(map)) => Some(map),
                None => None,
                Some(_) => bail!("the config of sqruff has no section {section:?}: {directive}"),
            };
        }
        if let Some(Value::Map(_)) = known.and_then(|known| known.get(*last)) {
            bail!("the config of sqruff has a section {last:?}, not a value: {directive}");
        }
        let value: Value = value
            .parse()
            .map_err(|()| anyhow!("the config of sqruff has an invalid value: {directive}"))?;
        let mut nested = Settings::from([((*last).to_owned(), value)]);
        for section in sections.iter().rev() {
            nested = Settings::from([((*section).to_owned(), Value::Map(nested))]);
        }
        check(&nested)?;
        config
            .process_inline_config(&format!("-- sqlfluff:{directive}"))
            .map_err(|error| anyhow!("{}", error.value))?;
    }
    Ok(config)
}

struct Expected {
    key: &'static str,
    what: &'static str,
    fits: fn(&Value) -> bool,
}

fn is_list(value: &Value) -> bool {
    match value {
        Value::None | Value::String(_) => true,
        Value::Array(values) => values.iter().all(|value| value.as_string().is_some()),
        _ => false,
    }
}

fn is_one_of(value: &Value, names: &[&str]) -> bool {
    value
        .as_string()
        .is_some_and(|value| names.contains(&value))
}

const CORE: &[Expected] = &[
    Expected {
        key: "dialect",
        what: "a dialect",
        fits: |value| match value {
            Value::None => true,
            Value::String(name) => DialectKind::from_str(name).is_ok(),
            _ => false,
        },
    },
    Expected {
        key: "rules",
        what: "a list",
        fits: is_list,
    },
    Expected {
        key: "exclude_rules",
        what: "a list",
        fits: is_list,
    },
    Expected {
        key: "warnings",
        what: "a list",
        fits: is_list,
    },
    Expected {
        key: "ignore",
        what: "a list",
        fits: is_list,
    },
    Expected {
        key: "max_line_length",
        what: "a whole number",
        fits: |value| value.as_int().is_some(),
    },
];

const INDENTATION: &[Expected] = &[
    Expected {
        key: "tab_space_size",
        what: "a whole number from 0 to 1000",
        fits: |value| {
            value
                .as_int()
                .is_some_and(|size| (0..=1000).contains(&size))
        },
    },
    Expected {
        key: "indent_unit",
        what: "space or tab",
        fits: |value| is_one_of(value, &["space", "tab"]),
    },
    Expected {
        key: "trailing_comments",
        what: "before or after",
        fits: |value| is_one_of(value, &["before", "after"]),
    },
    Expected {
        key: "implicit_indents",
        what: "forbid, allow or require",
        fits: |value| {
            value.as_bool().is_some() || is_one_of(value, &["forbid", "allow", "require"])
        },
    },
    Expected {
        key: "ignore_comment_lines",
        what: "True or False",
        fits: is_switch,
    },
];

const LAYOUT: &[Expected] = &[
    Expected {
        key: "spacing_before",
        what: "a kind of spacing",
        fits: is_spacing,
    },
    Expected {
        key: "spacing_after",
        what: "a kind of spacing",
        fits: is_spacing,
    },
    Expected {
        key: "spacing_within",
        what: "a kind of spacing",
        fits: is_spacing,
    },
    Expected {
        key: "line_position",
        what: "leading, trailing or alone",
        fits: |value| {
            value
                .as_string()
                .is_some_and(|value| value.parse::<LinePositionConfig>().is_ok())
        },
    },
    Expected {
        key: "keyword_line_position",
        what: "a word",
        fits: |value| value.as_string().is_some(),
    },
    Expected {
        key: "keyword_line_position_exclusions",
        what: "a list of types",
        fits: |value| value.as_string().is_some(),
    },
    Expected {
        key: "align_within",
        what: "a type",
        fits: |value| value.as_string().is_some_and(is_type),
    },
    Expected {
        key: "align_scope",
        what: "a type",
        fits: |value| value.as_string().is_some_and(is_type),
    },
    Expected {
        key: "alignment_coordinate_space",
        what: "source or templated",
        fits: |value| is_one_of(value, &["source", "templated"]),
    },
];

const SWITCHES_OF_RULES: &[&str] = &[
    "force_enable",
    "multiline_newline",
    "require_final_semicolon",
    "allow_space_in_identifier",
    "prefer_quoted_identifiers",
    "prefer_quoted_keywords",
    "case_sensitive",
];

fn is_switch(value: &Value) -> bool {
    value.as_bool().is_some()
}

fn is_type(name: &str) -> bool {
    name.parse::<SyntaxKind>().is_ok()
}

fn is_spacing(value: &Value) -> bool {
    let Some(value) = value.as_string() else {
        return false;
    };
    let Some(align) = value.strip_prefix("align") else {
        return ["single", "touch", "touch:inline", "single:inline", "any"].contains(&value);
    };
    if align.is_empty() {
        return true;
    }
    let parts: Vec<_> = align.split(':').skip(1).collect();
    !parts.is_empty()
        && parts.iter().take(3).all(|name| is_type(name))
        && parts
            .get(3)
            .is_none_or(|space| ["source", "templated"].contains(space))
}

fn section<'a>(settings: &'a Settings, name: &str) -> Result<Option<&'a Settings>> {
    match settings.get(name) {
        None => Ok(None),
        Some(Value::Map(map)) => Ok(Some(map)),
        Some(_) => bail!("the config of sqruff has a value where the section {name:?} belongs"),
    }
}

fn check_keys(name: &str, found: &Settings, expected: &[Expected]) -> Result<()> {
    for Expected { key, what, fits } in expected {
        if let Some(value) = found.get(*key)
            && !fits(value)
        {
            let value = match value {
                Value::String(text) => format!("{text:?}"),
                Value::Int(number) => number.to_string(),
                Value::Float(number) => number.to_string(),
                Value::Bool(true) => "True".to_owned(),
                Value::Bool(false) => "False".to_owned(),
                Value::None => "None".to_owned(),
                Value::Array(_) => "a list".to_owned(),
                Value::Map(_) => "a section".to_owned(),
            };
            if *key == "dialect" {
                bail!("the config of sqruff names the unknown dialect {value}");
            }
            bail!("the config of sqruff sets {key} in {name} to {value}, but it takes {what}");
        }
    }
    Ok(())
}

pub(super) fn check(settings: &Settings) -> Result<()> {
    if let Some(core) = section(settings, "core")? {
        check_keys("sqruff", core, CORE)?;
    }
    if let Some(indentation) = section(settings, "indentation")? {
        check_keys("indentation", indentation, INDENTATION)?;
    }
    if let Some(layout) = section(settings, "layout")?
        && let Some(types) = section(layout, "type")?
    {
        for name in types.keys() {
            if !is_type(name) {
                bail!("the config of sqruff has a layout for the unknown type {name:?}");
            }
            if let Some(layout) = section(types, name)? {
                check_keys(name, layout, LAYOUT)?;
            }
        }
    }
    for (rule, options) in section(settings, "rules")?.into_iter().flatten() {
        for (key, value) in options.as_map().into_iter().flatten() {
            if key.ends_with("capitalisation_policy") && value.as_string().is_none() {
                bail!("the config of sqruff sets {key} of {rule} to no policy");
            }
            if SWITCHES_OF_RULES.contains(&key.as_str()) && !is_switch(value) {
                bail!("the config of sqruff sets {key} of {rule} to no True or False");
            }
        }
    }
    Ok(())
}
