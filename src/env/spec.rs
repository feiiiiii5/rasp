use std::collections::BTreeMap;

use regex::Regex;
use schemars::JsonSchema;
use serde::Deserialize;

use super::dotenv::{self, ParseError};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub(crate) enum VarType {
    #[default]
    String,
    Int,
    Float,
    Bool,
    Url,
    Email,
    Enum,
    Regex,
    Json,
}

impl VarType {
    fn parse(text: &str) -> Option<Self> {
        Some(match text.to_ascii_lowercase().as_str() {
            "string" | "str" => Self::String,
            "int" | "integer" | "port" => Self::Int,
            "float" | "number" => Self::Float,
            "bool" | "boolean" => Self::Bool,
            "url" | "uri" => Self::Url,
            "email" => Self::Email,
            "enum" => Self::Enum,
            "regex" => Self::Regex,
            "json" => Self::Json,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct VarSpec {
    #[serde(rename = "type", default)]
    pub(crate) kind: VarType,
    #[serde(default)]
    pub(crate) required: Option<bool>,
    #[serde(default, deserialize_with = "scalar")]
    #[schemars(with = "Option<serde_json::Value>")]
    pub(crate) default: Option<String>,
    #[serde(default)]
    pub(crate) secret: bool,
    #[serde(default)]
    pub(crate) values: Vec<String>,
    #[serde(default)]
    pub(crate) pattern: Option<String>,
    #[serde(default)]
    pub(crate) min: Option<f64>,
    #[serde(default)]
    pub(crate) max: Option<f64>,
    #[serde(default)]
    pub(crate) description: Option<String>,
}

fn scalar<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<String>, D::Error> {
    let value = toml::Value::deserialize(deserializer)?;
    Ok(Some(match value {
        toml::Value::String(text) => text,
        other => other.to_string(),
    }))
}

const TRUE: &[&str] = &["true", "1", "yes", "on", "y"];
const FALSE: &[&str] = &["false", "0", "no", "off", "n"];

impl VarSpec {
    pub(crate) fn is_required(&self) -> bool {
        self.required.unwrap_or(false) && self.default.is_none()
    }

    pub(crate) fn check_definition(&self) -> Result<(), String> {
        match self.kind {
            VarType::Enum if self.values.is_empty() => {
                return Err("type enum needs `values`".to_owned());
            }
            VarType::Regex => {
                let Some(pattern) = &self.pattern else {
                    return Err("type regex needs `pattern`".to_owned());
                };
                if Regex::new(pattern).is_err() {
                    return Err("has an invalid `pattern`".to_owned());
                }
            }
            _ => {}
        }
        if let Some(default) = &self.default
            && self.validate(default).is_err()
        {
            return Err("has a default that does not match its own type".to_owned());
        }
        Ok(())
    }

    fn bounds(&self, value: f64, unit: &str) -> Result<(), String> {
        if let Some(min) = self.min
            && value < min
        {
            return Err(format!("must be at least {min}{unit}"));
        }
        if let Some(max) = self.max
            && value > max
        {
            return Err(format!("must be at most {max}{unit}"));
        }
        Ok(())
    }

    #[expect(
        clippy::cast_precision_loss,
        reason = "bounds checks tolerate float rounding"
    )]
    pub(crate) fn validate(&self, value: &str) -> Result<(), String> {
        let trimmed = value.trim();
        if trimmed.is_empty() {
            return if self.is_required() {
                Err("is required but empty".to_owned())
            } else {
                Ok(())
            };
        }
        match self.kind {
            VarType::String => self.bounds(value.chars().count() as f64, " characters long"),
            VarType::Int => {
                let parsed: i64 = trimmed
                    .parse()
                    .map_err(|_| "must be an integer".to_owned())?;
                self.bounds(parsed as f64, "")
            }
            VarType::Float => {
                let parsed: f64 = trimmed.parse().map_err(|_| "must be a number".to_owned())?;
                if !parsed.is_finite() {
                    return Err("must be a finite number".to_owned());
                }
                self.bounds(parsed, "")
            }
            VarType::Bool => {
                let lower = trimmed.to_ascii_lowercase();
                if TRUE.contains(&lower.as_str()) || FALSE.contains(&lower.as_str()) {
                    Ok(())
                } else {
                    Err("must be a boolean (true, false, 1, 0, yes, no, on or off)".to_owned())
                }
            }
            VarType::Url => match url::Url::parse(trimmed) {
                Ok(parsed) if parsed.has_host() || parsed.scheme() == "file" => Ok(()),
                _ => Err("must be an absolute URL with a scheme and host".to_owned()),
            },
            VarType::Email => {
                let valid = trimmed.split_once('@').is_some_and(|(local, domain)| {
                    !local.is_empty()
                        && !domain.starts_with('.')
                        && domain.contains('.')
                        && !domain.ends_with('.')
                        && !trimmed.chars().any(char::is_whitespace)
                        && !domain.contains('@')
                });
                if valid {
                    Ok(())
                } else {
                    Err("must be an email address".to_owned())
                }
            }
            VarType::Enum => {
                if self.values.iter().any(|allowed| allowed == trimmed) {
                    Ok(())
                } else {
                    Err(format!("must be one of {}", self.values.join(", ")))
                }
            }
            VarType::Regex => {
                let pattern = self.pattern.as_deref().unwrap_or(".*");
                match Regex::new(&format!("^(?:{pattern})$")) {
                    Ok(regex) if regex.is_match(value) => Ok(()),
                    Ok(_) => Err(format!("must match /{pattern}/")),
                    Err(_) => Err("has an invalid pattern in the schema".to_owned()),
                }
            }
            VarType::Json => serde_json::from_str::<serde_json::Value>(value)
                .map(drop)
                .map_err(|_| "must be valid JSON".to_owned()),
        }
    }
}

fn decorators(comment: &str) -> Vec<(String, Option<String>)> {
    let mut found = Vec::new();
    let mut rest = comment;
    while let Some(at) = rest.find('@') {
        let tail = rest.get(at + 1..).unwrap_or_default();
        if rest
            .get(..at)
            .and_then(|before| before.chars().next_back())
            .is_some_and(|c| !c.is_whitespace())
        {
            rest = tail;
            continue;
        }
        let name_end = tail
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
            .unwrap_or(tail.len());
        let name = tail.get(..name_end).unwrap_or_default().to_owned();
        let mut after = tail.get(name_end..).unwrap_or_default();
        let mut value = None;
        if let Some(stripped) = after.strip_prefix('=') {
            let mut depth = 0_usize;
            let mut quote: Option<char> = None;
            let mut end = stripped.len();
            for (index, c) in stripped.char_indices() {
                match (quote, c) {
                    (Some(q), c) if c == q => quote = None,
                    (None, '"' | '\'' | '/') if depth > 0 || index == 0 => quote = Some(c),
                    (None, '(') => depth += 1,
                    (None, ')') => depth = depth.saturating_sub(1),
                    (None, c) if c.is_whitespace() && depth == 0 => {
                        end = index;
                        break;
                    }
                    _ => {}
                }
            }
            value = Some(stripped.get(..end).unwrap_or_default().to_owned());
            after = stripped.get(end..).unwrap_or_default();
        }
        if !name.is_empty() {
            found.push((name, value));
        }
        rest = after;
    }
    found
}

fn unquote(text: &str) -> String {
    let trimmed = text.trim();
    for quote in ['"', '\'', '/'] {
        if let Some(inner) = trimmed
            .strip_prefix(quote)
            .and_then(|t| t.strip_suffix(quote))
        {
            return inner.to_owned();
        }
    }
    trimmed.to_owned()
}

fn apply_type(spec: &mut VarSpec, value: &str) -> Result<(), String> {
    let (name, argument) = match value.split_once('(') {
        Some((name, rest)) => (
            name,
            Some(rest.strip_suffix(')').ok_or("unclosed `(` in @type")?),
        ),
        None => (value, None),
    };
    spec.kind = VarType::parse(name).ok_or_else(|| format!("unknown type `{name}`"))?;
    match (spec.kind, argument) {
        (VarType::Enum, Some(list)) => {
            spec.values = list
                .split(',')
                .map(unquote)
                .filter(|v| !v.is_empty())
                .collect();
        }
        (VarType::Regex, Some(pattern)) => spec.pattern = Some(unquote(pattern)),
        (VarType::String | VarType::Int | VarType::Float, Some(range)) => {
            for part in range.split(',') {
                let Some((key, number)) = part.split_once('=') else {
                    continue;
                };
                let number: f64 = number
                    .trim()
                    .parse()
                    .map_err(|_| format!("bad number in @type `{value}`"))?;
                match key.trim() {
                    "min" | "minLength" => spec.min = Some(number),
                    "max" | "maxLength" => spec.max = Some(number),
                    other => return Err(format!("unknown @type option `{other}`")),
                }
            }
        }
        (_, None) => {}
        (_, Some(_)) => return Err(format!("type `{name}` takes no arguments")),
    }
    Ok(())
}

pub(crate) fn parse_schema(text: &str) -> (BTreeMap<String, VarSpec>, Vec<ParseError>) {
    let (entries, mut errors) = dotenv::parse(text);
    let mut vars = BTreeMap::new();
    for entry in entries {
        let mut spec = VarSpec::default();
        let mut description = Vec::new();
        for comment in &entry.comments {
            let found = decorators(comment);
            if found.is_empty() {
                description.push(comment.clone());
            }
            for (name, value) in found {
                let result = match (name.as_str(), value.as_deref()) {
                    ("type", Some(value)) => apply_type(&mut spec, value),
                    ("required", None) => {
                        spec.required = Some(true);
                        Ok(())
                    }
                    ("optional", None) => {
                        spec.required = Some(false);
                        Ok(())
                    }
                    ("secret" | "sensitive", None) => {
                        spec.secret = true;
                        Ok(())
                    }
                    ("min" | "max", Some(number)) => number
                        .parse::<f64>()
                        .map(|n| {
                            if name == "min" {
                                spec.min = Some(n);
                            } else {
                                spec.max = Some(n);
                            }
                        })
                        .map_err(|_| format!("@{name} needs a number")),
                    ("pattern", Some(pattern)) => {
                        spec.pattern = Some(unquote(pattern));
                        Ok(())
                    }
                    ("values", Some(list)) => {
                        spec.values = list.split(',').map(unquote).collect();
                        Ok(())
                    }
                    ("example" | "docs" | "description", _) => Ok(()),
                    (other, _) => Err(format!("unknown decorator @{other}")),
                };
                if let Err(message) = result {
                    errors.push(ParseError {
                        line: entry.line,
                        message: format!("{}: {message}", entry.key),
                    });
                }
            }
        }
        if !entry.value.is_empty() {
            spec.default = Some(entry.value.clone());
        }
        if !description.is_empty() {
            spec.description = Some(description.join(" "));
        }
        if let Err(message) = spec.check_definition() {
            errors.push(ParseError {
                line: entry.line,
                message: format!("{}: {message}", entry.key),
            });
        }
        drop(vars.insert(entry.key, spec));
    }
    (vars, errors)
}

#[cfg(test)]
mod tests {
    use super::{VarType, parse_schema};

    #[test]
    fn reads_decorators() {
        let text = "# Database\n# @type=url @required @secret\nDATABASE_URL=\n\n# @type=enum(dev, prod)\nMODE=dev\n# @type=regex(/^ghp_[a-z]+$/) @optional\nTOKEN=\n# @type=int(min=1,max=65535)\nPORT=3000\n# @bogus\nX=\n";
        let (vars, errors) = parse_schema(text);
        let db = &vars["DATABASE_URL"];
        assert_eq!(db.kind, VarType::Url, "url type");
        assert!(db.secret && db.is_required(), "secret and required");
        assert_eq!(db.description.as_deref(), Some("Database"), "description");
        let mode = &vars["MODE"];
        assert_eq!(mode.values, ["dev", "prod"], "enum values");
        assert_eq!(mode.default.as_deref(), Some("dev"), "default from value");
        assert!(
            mode.validate("prod").is_ok() && mode.validate("qa").is_err(),
            "enum check"
        );
        let token = &vars["TOKEN"];
        assert!(
            token.validate("ghp_abc").is_ok() && token.validate("nope").is_err(),
            "regex check"
        );
        let port = &vars["PORT"];
        assert!(
            port.validate("70000").is_err()
                && port.validate("x").is_err()
                && port.validate("80").is_ok(),
            "port check"
        );
        assert_eq!(errors.len(), 1, "unknown decorator: {errors:?}");
    }
}
