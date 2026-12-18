use std::borrow::Cow;

use jsonschema::json::{Array, Json, JsonNumber, Node, NodeIdentity, Object, SerdeJson};
use jsonschema::types::JsonType;
use serde_json::{Map, Number, Value};

pub(crate) struct TomlJson;

impl Json for TomlJson {
    type Node<'a> = TomlNode<'a>;
    type PreparedKey = String;
    type StringBuffer = ();

    const KEYS_PER_LOOKUP: usize = SerdeJson::KEYS_PER_LOOKUP;
    const SORTED_MEMBERS: bool = SerdeJson::SORTED_MEMBERS;
    const ACYCLIC: bool = SerdeJson::ACYCLIC;

    fn prepare_key(key: &str) -> String {
        SerdeJson::prepare_key(key)
    }

    fn with_string_node<T>(buffer: &mut (), string: &str, f: impl FnOnce(TomlNode<'_>) -> T) -> T {
        SerdeJson::with_string_node(buffer, string, |value| f(TomlNode(value)))
    }
}

#[derive(Clone, Copy)]
pub(crate) struct TomlNode<'a>(pub(crate) &'a Value);

pub(crate) struct TomlNumber<'a>(&'a Number);

impl JsonNumber for TomlNumber<'_> {
    fn as_u64(&self) -> Option<u64> {
        self.0.as_u64()
    }

    fn as_i64(&self) -> Option<i64> {
        self.0.as_i64()
    }

    fn as_f64(&self) -> Option<f64> {
        self.0.as_f64()
    }

    fn as_str(&self) -> Cow<'_, str> {
        JsonNumber::as_str(self.0)
    }

    fn to_number(&self) -> Cow<'_, Number> {
        Cow::Borrowed(self.0)
    }

    fn is_integer(&self) -> bool {
        !self.0.is_f64()
    }

    fn is_written_as_integer(&self) -> bool {
        !self.0.is_f64()
    }
}

impl<'a> Node<'a, TomlJson> for TomlNode<'a> {
    type Object = TomlObject<'a>;
    type Array = TomlArray<'a>;
    type Number = TomlNumber<'a>;

    fn as_object(&self) -> Option<TomlObject<'a>> {
        self.0.as_object().map(TomlObject)
    }

    fn as_array(&self) -> Option<TomlArray<'a>> {
        self.0.as_array().map(|items| TomlArray(items))
    }

    fn as_string(&self) -> Option<Cow<'a, str>> {
        self.0.as_str().map(Cow::Borrowed)
    }

    fn as_number(&self) -> Option<TomlNumber<'a>> {
        match self.0 {
            Value::Number(number) => Some(TomlNumber(number)),
            _ => None,
        }
    }

    fn as_boolean(&self) -> Option<bool> {
        self.0.as_bool()
    }

    fn is_null(&self) -> bool {
        self.0.is_null()
    }

    fn json_type(&self) -> JsonType {
        Node::<SerdeJson>::json_type(&self.0)
    }

    fn string_length(&self) -> Option<u64> {
        Node::<SerdeJson>::string_length(&self.0)
    }

    fn string_length_within(&self, min: u64, max: u64) -> Option<bool> {
        Node::<SerdeJson>::string_length_within(&self.0, min, max)
    }

    fn equals_value(&self, expected: &Value) -> bool {
        Node::<SerdeJson>::equals_value(&self.0, expected)
    }

    fn to_value(&self) -> Cow<'a, Value> {
        Cow::Borrowed(self.0)
    }

    fn identity(&self) -> Option<NodeIdentity> {
        Node::<SerdeJson>::identity(&self.0)
    }
}

pub(crate) struct TomlObject<'a>(&'a Map<String, Value>);

pub(crate) struct Members<'a>(serde_json::map::Iter<'a>);

impl<'a> Iterator for Members<'a> {
    type Item = (&'a str, TomlNode<'a>);

    fn next(&mut self) -> Option<Self::Item> {
        self.0
            .next()
            .map(|(key, value)| (key.as_str(), TomlNode(value)))
    }
}

impl<'a> Object<'a, TomlJson> for TomlObject<'a> {
    type Node = TomlNode<'a>;
    type MemberName = &'a str;
    type MembersIter = Members<'a>;

    fn len(&self) -> usize {
        self.0.len()
    }

    fn get(&self, key: &String) -> Option<TomlNode<'a>> {
        Object::<SerdeJson>::get(&self.0, key).map(TomlNode)
    }

    fn members(&self) -> Members<'a> {
        Members(self.0.iter())
    }
}

pub(crate) struct TomlArray<'a>(&'a [Value]);

pub(crate) struct Elements<'a>(std::slice::Iter<'a, Value>);

impl<'a> Iterator for Elements<'a> {
    type Item = TomlNode<'a>;

    fn next(&mut self) -> Option<TomlNode<'a>> {
        self.0.next().map(TomlNode)
    }
}

impl<'a> Array<'a, TomlJson> for TomlArray<'a> {
    type Node = TomlNode<'a>;
    type ElementsIter = Elements<'a>;

    fn len(&self) -> usize {
        self.0.len()
    }

    fn elements(&self) -> Elements<'a> {
        Elements(self.0.iter())
    }

    fn is_unique(&self) -> bool {
        Array::<SerdeJson>::is_unique(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{TomlJson, TomlNode};

    #[test]
    fn whole_floats_are_integers_in_json_but_not_in_toml() {
        let schema = json!({ "type": "integer", "minimum": 1 });
        let json = jsonschema::validator_for(&schema).unwrap();
        let toml = jsonschema::ValidationOptions::<_, TomlJson>::default()
            .build(&schema)
            .unwrap();
        assert!(json.is_valid(&json!(80.0)));
        assert!(!toml.is_valid(TomlNode(&json!(80.0))));
        assert!(toml.is_valid(TomlNode(&json!(80))));
        assert!(!toml.is_valid(TomlNode(&json!(0))));
        let number = json!({ "type": "number", "maximum": 2 });
        let toml = jsonschema::ValidationOptions::<_, TomlJson>::default()
            .build(&number)
            .unwrap();
        assert!(toml.is_valid(TomlNode(&json!(1.5))));
        assert!(toml.is_valid(TomlNode(&json!(2))));
        assert!(!toml.is_valid(TomlNode(&json!(2.5))));
    }
}
