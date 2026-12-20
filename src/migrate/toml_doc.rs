use toml_edit::{DocumentMut, Item, Table, Value};

pub(crate) enum Set {
    Added,
    Same,
    Conflict(String),
}

fn table<'a>(doc: &'a mut DocumentMut, path: &[&str]) -> Option<&'a mut Table> {
    let mut current = doc.as_table_mut();
    for key in path {
        let entry = current.entry(key).or_insert_with(|| {
            let mut table = Table::new();
            table.set_implicit(true);
            Item::Table(table)
        });
        if let Some(inline) = entry.as_inline_table().cloned() {
            *entry = Item::Table(inline.into_table());
        }
        current = entry.as_table_mut()?;
    }
    Some(current)
}

fn normalized(value: &Value) -> String {
    let mut value = value.clone();
    value.decor_mut().clear();
    if let Value::Array(array) = &mut value {
        for item in array.iter_mut() {
            item.decor_mut().clear();
        }
        array.set_trailing("");
        array.set_trailing_comma(false);
    }
    value.to_string()
}

pub(crate) fn set(doc: &mut DocumentMut, path: &[&str], key: &str, value: Value) -> Set {
    let Some(table) = table(doc, path) else {
        return Set::Conflict("a value that is not a table".to_owned());
    };
    if let Some(existing) = table.get(key) {
        let existing_value = existing.as_value().map(normalized);
        if existing_value.as_deref() == Some(normalized(&value).as_str()) {
            return Set::Same;
        }
        return Set::Conflict(
            existing_value.unwrap_or_else(|| existing.to_string().trim().to_owned()),
        );
    }
    drop(table.insert(key, Item::Value(value)));
    Set::Added
}

pub(crate) fn put(doc: &mut DocumentMut, path: &[&str], key: &str, value: Value) {
    if let Some(table) = table(doc, path) {
        drop(table.insert(key, Item::Value(value)));
    }
}

pub(crate) fn get<'a>(doc: &'a DocumentMut, path: &[&str], key: &str) -> Option<&'a Item> {
    let mut current = doc.as_item();
    for part in path {
        current = current.get(part)?;
    }
    current.get(key)
}

pub(crate) fn remove(doc: &mut DocumentMut, path: &[&str]) -> bool {
    let Some((last, parents)) = path.split_last() else {
        return false;
    };
    let mut current: &mut dyn toml_edit::TableLike = doc.as_table_mut();
    for key in parents {
        let Some(next) = current.get_mut(key).and_then(Item::as_table_like_mut) else {
            return false;
        };
        current = next;
    }
    current.remove(last).is_some()
}

pub(crate) fn strings<I, S>(items: I) -> Value
where
    I: IntoIterator<Item = S>,
    S: Into<String>,
{
    let mut array = toml_edit::Array::new();
    for item in items {
        array.push(item.into());
    }
    Value::Array(array)
}
