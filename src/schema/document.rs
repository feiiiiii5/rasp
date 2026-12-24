use std::borrow::Cow;

use jsonschema::json::{Array, Json, JsonNumber, Node, NodeIdentity, Object, SerdeJson};
use jsonschema::types::JsonType;
use serde_json::{Map, Number, Value};

pub(crate) struct DocumentJson;

impl Json for DocumentJson {
    type Node<'a> = DocumentNode<'a>;
    type PreparedKey = String;
    type StringBuffer = ();

    const KEYS_PER_LOOKUP: usize = SerdeJson::KEYS_PER_LOOKUP;
    const SORTED_MEMBERS: bool = SerdeJson::SORTED_MEMBERS;
    const ACYCLIC: bool = SerdeJson::ACYCLIC;

    fn prepare_key(key: &str) -> String {
        SerdeJson::prepare_key(key)
    }

    fn with_string_node<T>(
        buffer: &mut (),
        string: &str,
        f: impl FnOnce(DocumentNode<'_>) -> T,
    ) -> T {
        SerdeJson::with_string_node(buffer, string, |value| f(DocumentNode::json(value)))
    }
}

#[derive(Clone, Copy)]
pub(crate) struct DocumentNode<'a> {
    value: &'a Value,
    toml: bool,
}

impl<'a> DocumentNode<'a> {
    pub(crate) const fn new(value: &'a Value, toml: bool) -> Self {
        Self { value, toml }
    }

    pub(crate) const fn json(value: &'a Value) -> Self {
        Self::new(value, false)
    }
}

pub(crate) struct DocumentNumber<'a> {
    number: &'a Number,
    toml: bool,
}

impl JsonNumber for DocumentNumber<'_> {
    fn as_u64(&self) -> Option<u64> {
        self.number.as_u64()
    }

    fn as_i64(&self) -> Option<i64> {
        self.number.as_i64()
    }

    fn as_f64(&self) -> Option<f64> {
        self.number.as_f64()
    }

    fn as_str(&self) -> Cow<'_, str> {
        JsonNumber::as_str(self.number)
    }

    fn to_number(&self) -> Cow<'_, Number> {
        Cow::Borrowed(self.number)
    }

    fn is_integer(&self) -> bool {
        if self.toml {
            !self.number.is_f64()
        } else {
            JsonNumber::is_integer(self.number)
        }
    }

    fn is_written_as_integer(&self) -> bool {
        if self.toml {
            !self.number.is_f64()
        } else {
            JsonNumber::is_written_as_integer(self.number)
        }
    }
}

impl<'a> Node<'a, DocumentJson> for DocumentNode<'a> {
    type Object = DocumentObject<'a>;
    type Array = DocumentArray<'a>;
    type Number = DocumentNumber<'a>;

    fn as_object(&self) -> Option<DocumentObject<'a>> {
        self.value.as_object().map(|members| DocumentObject {
            members,
            toml: self.toml,
        })
    }

    fn as_array(&self) -> Option<DocumentArray<'a>> {
        self.value.as_array().map(|items| DocumentArray {
            items,
            toml: self.toml,
        })
    }

    fn as_string(&self) -> Option<Cow<'a, str>> {
        self.value.as_str().map(Cow::Borrowed)
    }

    fn as_number(&self) -> Option<DocumentNumber<'a>> {
        match self.value {
            Value::Number(number) => Some(DocumentNumber {
                number,
                toml: self.toml,
            }),
            _ => None,
        }
    }

    fn as_boolean(&self) -> Option<bool> {
        self.value.as_bool()
    }

    fn is_null(&self) -> bool {
        self.value.is_null()
    }

    fn json_type(&self) -> JsonType {
        Node::<SerdeJson>::json_type(&self.value)
    }

    fn string_length(&self) -> Option<u64> {
        Node::<SerdeJson>::string_length(&self.value)
    }

    fn string_length_within(&self, min: u64, max: u64) -> Option<bool> {
        Node::<SerdeJson>::string_length_within(&self.value, min, max)
    }

    fn equals_value(&self, expected: &Value) -> bool {
        Node::<SerdeJson>::equals_value(&self.value, expected)
    }

    fn to_value(&self) -> Cow<'a, Value> {
        Cow::Borrowed(self.value)
    }

    fn identity(&self) -> Option<NodeIdentity> {
        Node::<SerdeJson>::identity(&self.value)
    }
}

pub(crate) struct DocumentObject<'a> {
    members: &'a Map<String, Value>,
    toml: bool,
}

pub(crate) struct Members<'a> {
    members: serde_json::map::Iter<'a>,
    toml: bool,
}

impl<'a> Iterator for Members<'a> {
    type Item = (&'a str, DocumentNode<'a>);

    fn next(&mut self) -> Option<Self::Item> {
        self.members
            .next()
            .map(|(key, value)| (key.as_str(), DocumentNode::new(value, self.toml)))
    }
}

impl<'a> Object<'a, DocumentJson> for DocumentObject<'a> {
    type Node = DocumentNode<'a>;
    type MemberName = &'a str;
    type MembersIter = Members<'a>;

    fn len(&self) -> usize {
        self.members.len()
    }

    fn get(&self, key: &String) -> Option<DocumentNode<'a>> {
        Object::<SerdeJson>::get(&self.members, key)
            .map(|value| DocumentNode::new(value, self.toml))
    }

    fn members(&self) -> Members<'a> {
        Members {
            members: self.members.iter(),
            toml: self.toml,
        }
    }
}

pub(crate) struct DocumentArray<'a> {
    items: &'a [Value],
    toml: bool,
}

pub(crate) struct Elements<'a> {
    items: std::slice::Iter<'a, Value>,
    toml: bool,
}

impl<'a> Iterator for Elements<'a> {
    type Item = DocumentNode<'a>;

    fn next(&mut self) -> Option<DocumentNode<'a>> {
        self.items
            .next()
            .map(|value| DocumentNode::new(value, self.toml))
    }
}

impl<'a> Array<'a, DocumentJson> for DocumentArray<'a> {
    type Node = DocumentNode<'a>;
    type ElementsIter = Elements<'a>;

    fn len(&self) -> usize {
        self.items.len()
    }

    fn elements(&self) -> Elements<'a> {
        Elements {
            items: self.items.iter(),
            toml: self.toml,
        }
    }

    fn is_unique(&self) -> bool {
        Array::<SerdeJson>::is_unique(&self.items)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{DocumentJson, DocumentNode};

    #[test]
    fn whole_floats_are_integers_in_json_but_not_in_toml() {
        let schema = json!({ "type": "integer", "minimum": 1 });
        let validator = jsonschema::ValidationOptions::<_, DocumentJson>::default()
            .build(&schema)
            .unwrap();
        assert!(validator.is_valid(DocumentNode::json(&json!(80.0))));
        assert!(!validator.is_valid(DocumentNode::json(&json!(80.5))));
        assert!(!validator.is_valid(DocumentNode::new(&json!(80.0), true)));
        assert!(validator.is_valid(DocumentNode::new(&json!(80), true)));
        assert!(!validator.is_valid(DocumentNode::new(&json!(0), true)));
        let number = json!({ "type": "number", "maximum": 2 });
        let toml = jsonschema::ValidationOptions::<_, DocumentJson>::default()
            .build(&number)
            .unwrap();
        assert!(toml.is_valid(DocumentNode::new(&json!(1.5), true)));
        assert!(toml.is_valid(DocumentNode::new(&json!(2), true)));
        assert!(!toml.is_valid(DocumentNode::new(&json!(2.5), true)));
    }
}
