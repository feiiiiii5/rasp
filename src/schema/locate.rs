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
        Syntax::Toml => format!(
            r#"(?m)(^[ \t]*["']?{escaped}["']?[ \t]*=|^[ \t]*\[\[?[^\]]*\b{escaped}["']?\]\]?|[{{,]\s*["']?{escaped}["']?\s*=)"#
        ),
    };
    Regex::new(&pattern).ok()
}

pub(crate) fn line(text: &str, pointer: &str, syntax: Syntax, document: usize) -> usize {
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
        assert_eq!(line(json, "", Syntax::Json, 0), 1, "root");
    }
}
