use regex::Regex;

use super::Syntax;

fn unescape(segment: &str) -> String {
    segment.replace("~1", "/").replace("~0", "~")
}

fn document_start(text: &str, syntax: Syntax, document: usize) -> usize {
    if syntax != Syntax::Yaml || document == 0 {
        return 0;
    }
    let mut starts = Vec::new();
    let mut content_before = false;
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        let trimmed = line.trim_end();
        if trimmed == "---" || trimmed.starts_with("--- ") {
            if starts.is_empty() && content_before {
                starts.push(0);
            }
            starts.push(offset + line.len());
        } else if !trimmed.is_empty() && !trimmed.starts_with('#') {
            content_before = true;
        }
        offset += line.len();
    }
    starts.get(document).copied().unwrap_or(0)
}

fn key_pattern(key: &str, syntax: Syntax) -> Option<Regex> {
    let escaped = regex::escape(key);
    let pattern = match syntax {
        Syntax::Json | Syntax::Json5 => format!(r#"["']?{escaped}["']?\s*:"#),
        Syntax::Yaml => format!(r#"(?m)^[ \t-]*["']?{escaped}["']?[ \t]*:"#),
        Syntax::Toml => return None,
    };
    Regex::new(&pattern).ok()
}

fn pointer_offset(text: &str, pointer: &str, syntax: Syntax, document: usize) -> usize {
    let mut cursor = document_start(text, syntax, document);
    let mut found = cursor;
    for segment in pointer.split('/').skip(1) {
        if segment.chars().all(|c| c.is_ascii_digit()) && !segment.is_empty() {
            continue;
        }
        let key = unescape(segment);
        let Some(pattern) = key_pattern(&key, syntax) else {
            break;
        };
        let Some(hit) = text.get(cursor..).and_then(|rest| pattern.find(rest)) else {
            break;
        };
        cursor += hit.start();
        found = cursor;
        cursor += hit.len();
    }
    found
}

#[derive(Clone, Copy)]
enum Node<'a> {
    Item(&'a toml_edit::Item),
    Table(&'a toml_edit::Table),
    Value(&'a toml_edit::Value),
}

fn entry<'a>(table: &'a dyn toml_edit::TableLike, key: &str) -> Option<(Option<usize>, Node<'a>)> {
    let (name, item) = table.get_key_value(key)?;
    Some((name.span().map(|span| span.start), Node::Item(item)))
}

fn step<'a>(node: Node<'a>, key: &str) -> Option<(Option<usize>, Node<'a>)> {
    let index = key.parse::<usize>().ok();
    match node {
        Node::Item(toml_edit::Item::ArrayOfTables(tables)) => {
            let table = tables.get(index?)?;
            Some((table.span().map(|span| span.start), Node::Table(table)))
        }
        Node::Item(toml_edit::Item::Value(value)) | Node::Value(value) => match value {
            toml_edit::Value::Array(array) => {
                let value = array.get(index?)?;
                Some((value.span().map(|span| span.start), Node::Value(value)))
            }
            toml_edit::Value::InlineTable(table) => entry(table, key),
            _ => None,
        },
        Node::Item(item) => entry(item.as_table_like()?, key),
        Node::Table(table) => entry(table, key),
    }
}

fn toml_offset(text: &str, pointer: &str) -> usize {
    let Ok(document) = toml_edit::Document::parse(text) else {
        return 0;
    };
    let mut node = Node::Item(document.as_item());
    let mut found = 0;
    for segment in pointer.split('/').skip(1) {
        let Some((start, next)) = step(node, &unescape(segment)) else {
            break;
        };
        found = start.unwrap_or(found);
        node = next;
    }
    found
}

pub(crate) fn line(text: &str, pointer: &str, syntax: Syntax, document: usize) -> usize {
    let found = if syntax == Syntax::Toml {
        toml_offset(text, pointer)
    } else {
        pointer_offset(text, pointer, syntax, document)
    };
    text.get(..found)
        .map_or(1, |before| before.matches('\n').count() + 1)
}

#[cfg(test)]
mod tests {
    use super::{Syntax, line};

    #[test]
    fn finds_nested_keys() {
        let json = "{\n  \"name\": \"x\",\n  \"db\": {\n    \"port\": 0\n  }\n}\n";
        assert_eq!(line(json, "/db/port", Syntax::Json, 0), 4, "json");
        let yaml = "name: x\nservices:\n  - name: web\n    port: 0\n";
        assert_eq!(line(yaml, "/services/0/port", Syntax::Yaml, 0), 4, "yaml");
        let toml = "name = 'x'\n[db]\nport = 0\n";
        assert_eq!(line(toml, "/db/port", Syntax::Toml, 0), 3, "toml");
        let dotted = "[a]\nx = 1\n[audit.web]\nruns = 'x'\n[[hooks.pre-commit.commands]]\nrun = 'make'\nglob = 3\n";
        assert_eq!(
            line(dotted, "/audit/web/runs", Syntax::Toml, 0),
            4,
            "dotted header"
        );
        assert_eq!(
            line(dotted, "/hooks/pre-commit/commands/0/glob", Syntax::Toml, 0),
            7,
            "array of tables"
        );
        assert_eq!(line(json, "", Syntax::Json, 0), 1, "root");
        let tables = "[[hooks.pre-commit.commands]]\nrun = 'a'\nglob = '*.ts'\n[[hooks.pre-commit.commands]]\nrun = 'b'\nglob = 3\n";
        assert_eq!(
            line(tables, "/hooks/pre-commit/commands/1/glob", Syntax::Toml, 0),
            6,
            "second table of an array"
        );
        assert_eq!(
            line(tables, "/hooks/pre-commit/commands/1", Syntax::Toml, 0),
            4,
            "header of the second table"
        );
        let suffix = "[audit]\n[tasks.web]\nrun = 'x'\n[audit.web]\nbad = 1\n";
        assert_eq!(
            line(suffix, "/audit/web", Syntax::Toml, 0),
            4,
            "full dotted header"
        );
        let keys = "[tasks]\nbuild.run = 3\n[loc]\ncolumns = { width = 1 }\nlist = [1, 'x']\n";
        assert_eq!(
            line(keys, "/tasks/build/run", Syntax::Toml, 0),
            2,
            "dotted key"
        );
        assert_eq!(
            line(keys, "/loc/columns/width", Syntax::Toml, 0),
            4,
            "inline table"
        );
        assert_eq!(line(keys, "/loc/list/1", Syntax::Toml, 0), 5, "array value");
        assert_eq!(
            line(keys, "/loc/missing", Syntax::Toml, 0),
            3,
            "missing key"
        );
    }
}
