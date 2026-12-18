use std::collections::BTreeMap;

use anyhow::{Result, bail};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Map, Value, json};

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(untagged)]
pub(crate) enum Field {
    Short(String),
    Full(Box<FieldSpec>),
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag is an independent Zod modifier"
)]
pub(crate) struct FieldSpec {
    #[serde(rename = "type")]
    pub(crate) kind: String,
    #[serde(default)]
    pub(crate) optional: bool,
    #[serde(default)]
    pub(crate) nullable: bool,
    #[serde(default)]
    pub(crate) min: Option<f64>,
    #[serde(default)]
    pub(crate) max: Option<f64>,
    #[serde(default)]
    pub(crate) length: Option<u64>,
    #[serde(default)]
    pub(crate) gt: Option<f64>,
    #[serde(default)]
    pub(crate) lt: Option<f64>,
    #[serde(default)]
    pub(crate) multiple_of: Option<f64>,
    #[serde(default)]
    pub(crate) regex: Option<String>,
    #[serde(default)]
    pub(crate) starts_with: Option<String>,
    #[serde(default)]
    pub(crate) ends_with: Option<String>,
    #[serde(default)]
    pub(crate) includes: Option<String>,
    #[serde(default)]
    #[schemars(with = "Vec<serde_json::Value>")]
    pub(crate) values: Vec<toml::Value>,
    #[serde(default)]
    #[schemars(with = "Option<serde_json::Value>")]
    pub(crate) value: Option<toml::Value>,
    #[serde(default)]
    pub(crate) items: Option<Field>,
    #[serde(default)]
    pub(crate) keys: Option<Field>,
    #[serde(default)]
    pub(crate) shape: BTreeMap<String, Field>,
    #[serde(default)]
    pub(crate) strict: bool,
    #[serde(default)]
    pub(crate) of: Vec<Field>,
    #[serde(default)]
    pub(crate) unique: bool,
    #[serde(default)]
    pub(crate) nonempty: bool,
    #[serde(default)]
    pub(crate) description: Option<String>,
    #[serde(default, rename = "default")]
    #[schemars(with = "Option<serde_json::Value>")]
    pub(crate) fallback: Option<toml::Value>,
}

pub(crate) fn toml_to_json(value: &toml::Value) -> Value {
    match value {
        toml::Value::String(text) => Value::String(text.clone()),
        toml::Value::Integer(n) => json!(n),
        toml::Value::Float(f) => json!(f),
        toml::Value::Boolean(b) => Value::Bool(*b),
        toml::Value::Datetime(d) => Value::String(d.to_string()),
        toml::Value::Array(items) => Value::Array(items.iter().map(toml_to_json).collect()),
        toml::Value::Table(table) => Value::Object(
            table
                .iter()
                .map(|(k, v)| (k.clone(), toml_to_json(v)))
                .collect(),
        ),
    }
}

impl Field {
    fn spec(&self) -> FieldSpec {
        match self {
            Self::Full(spec) => (**spec).clone(),
            Self::Short(text) => short(text),
        }
    }

    pub(crate) fn optional(&self) -> bool {
        self.spec().optional
    }

    pub(crate) fn compile(&self) -> Result<Value> {
        compile(&self.spec())
    }
}

fn short(text: &str) -> FieldSpec {
    let mut text = text.trim();
    let mut optional = false;
    let mut nullable = false;
    loop {
        if let Some(rest) = text.strip_suffix('?') {
            optional = true;
            text = rest.trim_end();
        } else if let Some(rest) = text.strip_suffix("| null") {
            nullable = true;
            text = rest.trim_end();
        } else {
            break;
        }
    }
    if let Some(inner) = text.strip_suffix("[]") {
        return FieldSpec {
            kind: "array".to_owned(),
            optional,
            nullable,
            items: Some(Field::Short(inner.to_owned())),
            ..FieldSpec::default()
        };
    }
    FieldSpec {
        kind: text.to_owned(),
        optional,
        nullable,
        ..FieldSpec::default()
    }
}

fn insert(object: &mut Map<String, Value>, key: &str, value: Option<Value>) {
    if let Some(value) = value {
        drop(object.insert(key.to_owned(), value));
    }
}

fn number(n: f64) -> Value {
    if n.fract() == 0.0 && n.abs() < 9.0e15 {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "checked to be a whole number in range"
        )]
        let integer = n as i64;
        json!(integer)
    } else {
        json!(n)
    }
}

fn whole(n: f64) -> Value {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to a non-negative whole number"
    )]
    let count = n.max(0.0).floor() as u64;
    json!(count)
}

fn escape_regex(text: &str) -> String {
    regex::escape(text)
}

#[expect(
    clippy::too_many_lines,
    reason = "one arm per type mirrors the Zod surface"
)]
fn compile(spec: &FieldSpec) -> Result<Value> {
    let mut object = Map::new();
    let kind = spec.kind.as_str();
    match kind {
        "string" | "email" | "url" | "uri" | "uuid" | "datetime" | "date" | "time" | "ipv4"
        | "ipv6" | "hostname" => {
            insert(&mut object, "type", Some(json!("string")));
            let format = match kind {
                "email" => Some("email"),
                "url" | "uri" => Some("uri"),
                "uuid" => Some("uuid"),
                "datetime" => Some("date-time"),
                "date" => Some("date"),
                "time" => Some("time"),
                "ipv4" => Some("ipv4"),
                "ipv6" => Some("ipv6"),
                "hostname" => Some("hostname"),
                _ => None,
            };
            insert(&mut object, "format", format.map(|f| json!(f)));
            let min = spec
                .length
                .map(|l| json!(l))
                .or_else(|| spec.min.map(whole))
                .or_else(|| spec.nonempty.then(|| json!(1)));
            insert(&mut object, "minLength", min);
            insert(
                &mut object,
                "maxLength",
                spec.length
                    .map(|l| json!(l))
                    .or_else(|| spec.max.map(whole)),
            );
            let mut patterns = Vec::new();
            if let Some(regex) = &spec.regex {
                if regex::Regex::new(regex).is_err() {
                    bail!("invalid regex `{regex}`");
                }
                patterns.push(regex.clone());
            }
            if let Some(prefix) = &spec.starts_with {
                patterns.push(format!("^{}", escape_regex(prefix)));
            }
            if let Some(suffix) = &spec.ends_with {
                patterns.push(format!("{}$", escape_regex(suffix)));
            }
            if let Some(part) = &spec.includes {
                patterns.push(escape_regex(part));
            }
            match patterns.as_slice() {
                [] => {}
                [one] => insert(&mut object, "pattern", Some(json!(one))),
                many => insert(
                    &mut object,
                    "allOf",
                    Some(Value::Array(
                        many.iter().map(|p| json!({ "pattern": p })).collect(),
                    )),
                ),
            }
        }
        "int" | "integer" | "number" | "float" | "port" => {
            let integer = matches!(kind, "int" | "integer" | "port");
            insert(
                &mut object,
                "type",
                Some(json!(if integer { "integer" } else { "number" })),
            );
            let (min, max) = if kind == "port" {
                (spec.min.or(Some(1.0)), spec.max.or(Some(65535.0)))
            } else {
                (spec.min, spec.max)
            };
            insert(&mut object, "minimum", min.map(number));
            insert(&mut object, "maximum", max.map(number));
            insert(&mut object, "exclusiveMinimum", spec.gt.map(number));
            insert(&mut object, "exclusiveMaximum", spec.lt.map(number));
            insert(&mut object, "multipleOf", spec.multiple_of.map(number));
        }
        "bool" | "boolean" => insert(&mut object, "type", Some(json!("boolean"))),
        "null" => insert(&mut object, "type", Some(json!("null"))),
        "any" | "unknown" => {}
        "enum" => {
            if spec.values.is_empty() {
                bail!("type enum needs `values`");
            }
            insert(
                &mut object,
                "enum",
                Some(Value::Array(spec.values.iter().map(toml_to_json).collect())),
            );
        }
        "literal" => {
            let Some(value) = &spec.value else {
                bail!("type literal needs `value`");
            };
            insert(&mut object, "const", Some(toml_to_json(value)));
        }
        "array" | "tuple" if kind == "tuple" || spec.of.is_empty() => {
            insert(&mut object, "type", Some(json!("array")));
            if kind == "tuple" {
                bail!("type tuple needs `of`");
            }
            if let Some(items) = &spec.items {
                insert(&mut object, "items", Some(items.compile()?));
            }
            let min = spec
                .length
                .map(|l| json!(l))
                .or_else(|| spec.min.map(whole))
                .or_else(|| spec.nonempty.then(|| json!(1)));
            insert(&mut object, "minItems", min);
            insert(
                &mut object,
                "maxItems",
                spec.length
                    .map(|l| json!(l))
                    .or_else(|| spec.max.map(whole)),
            );
            if spec.unique {
                insert(&mut object, "uniqueItems", Some(json!(true)));
            }
        }
        "tuple" | "array" => {
            insert(&mut object, "type", Some(json!("array")));
            let items = spec
                .of
                .iter()
                .map(Field::compile)
                .collect::<Result<Vec<_>>>()?;
            let count = items.len();
            insert(&mut object, "prefixItems", Some(Value::Array(items)));
            insert(&mut object, "minItems", Some(json!(count)));
            insert(&mut object, "items", Some(json!(false)));
        }
        "object" => {
            return object_schema(
                &spec.shape,
                spec.strict,
                spec.nullable,
                spec.description.as_deref(),
            );
        }
        "record" => {
            insert(&mut object, "type", Some(json!("object")));
            if let Some(items) = &spec.items {
                insert(&mut object, "additionalProperties", Some(items.compile()?));
            }
            if let Some(keys) = &spec.keys {
                insert(&mut object, "propertyNames", Some(keys.compile()?));
            }
            insert(
                &mut object,
                "minProperties",
                spec.min
                    .map(whole)
                    .or_else(|| spec.nonempty.then(|| json!(1))),
            );
            insert(&mut object, "maxProperties", spec.max.map(whole));
        }
        "union" => {
            if spec.of.is_empty() {
                bail!("type union needs `of`");
            }
            let options = spec
                .of
                .iter()
                .map(Field::compile)
                .collect::<Result<Vec<_>>>()?;
            insert(&mut object, "anyOf", Some(Value::Array(options)));
        }
        "intersection" => {
            if spec.of.is_empty() {
                bail!("type intersection needs `of`");
            }
            let parts = spec
                .of
                .iter()
                .map(Field::compile)
                .collect::<Result<Vec<_>>>()?;
            insert(&mut object, "allOf", Some(Value::Array(parts)));
        }
        other => bail!(
            "unknown type `{other}`; use string, email, url, uuid, datetime, date, int, number, port, bool, null, any, enum, literal, array, tuple, object, record, union or intersection"
        ),
    }
    insert(
        &mut object,
        "description",
        spec.description.as_ref().map(|d| json!(d)),
    );
    insert(
        &mut object,
        "default",
        spec.fallback.as_ref().map(toml_to_json),
    );
    let compiled = Value::Object(object);
    Ok(if spec.nullable {
        json!({ "anyOf": [compiled, { "type": "null" }] })
    } else {
        compiled
    })
}

pub(crate) fn object_schema(
    shape: &BTreeMap<String, Field>,
    strict: bool,
    nullable: bool,
    description: Option<&str>,
) -> Result<Value> {
    let mut properties = Map::new();
    let mut required = Vec::new();
    for (key, field) in shape {
        let compiled = field
            .compile()
            .map_err(|error| anyhow::anyhow!("field `{key}`: {error}"))?;
        drop(properties.insert(key.clone(), compiled));
        if !field.optional() {
            required.push(json!(key));
        }
    }
    let mut object = Map::new();
    drop(object.insert("type".to_owned(), json!("object")));
    drop(object.insert("properties".to_owned(), Value::Object(properties)));
    if !required.is_empty() {
        drop(object.insert("required".to_owned(), Value::Array(required)));
    }
    if strict {
        drop(object.insert("additionalProperties".to_owned(), json!(false)));
    }
    if let Some(description) = description {
        drop(object.insert("description".to_owned(), json!(description)));
    }
    let compiled = Value::Object(object);
    Ok(if nullable {
        json!({ "anyOf": [compiled, { "type": "null" }] })
    } else {
        compiled
    })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use serde_json::json;

    use super::{Field, object_schema};

    #[test]
    fn compiles_shapes() {
        let shape: BTreeMap<String, Field> = toml::from_str(
            r#"
name = "string"
tags = "string[]?"
port = { type = "port" }
mode = { type = "enum", values = ["a", "b"] }
db = { type = "object", strict = true, shape = { url = "url" } }
"#,
        )
        .unwrap();
        let schema = object_schema(&shape, true, false, None).unwrap();
        assert_eq!(
            schema["required"],
            json!(["db", "mode", "name", "port"]),
            "required keys"
        );
        assert_eq!(
            schema["properties"]["tags"]["items"]["type"],
            json!("string"),
            "array shorthand"
        );
        assert_eq!(
            schema["properties"]["port"]["maximum"],
            json!(65535),
            "port bounds"
        );
        assert_eq!(
            schema["properties"]["db"]["additionalProperties"],
            json!(false),
            "strict nested"
        );
        assert_eq!(schema["additionalProperties"], json!(false), "strict root");
        let validator = jsonschema::validator_for(&schema).unwrap();
        assert!(
            validator.is_valid(
                &json!({"name": "x", "port": 80, "mode": "a", "db": {"url": "https://x.dev"}})
            ),
            "valid"
        );
        assert!(
            !validator.is_valid(
                &json!({"name": "x", "port": 0, "mode": "a", "db": {"url": "https://x.dev"}})
            ),
            "port 0"
        );
        assert!(
            !validator.is_valid(
                &json!({"name": "x", "port": 80, "mode": "c", "db": {"url": "https://x.dev"}})
            ),
            "enum"
        );
    }
}
