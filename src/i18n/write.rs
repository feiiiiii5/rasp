use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;

use anyhow::{Context, Result, bail};
use serde_json::{Map, Value};

use super::formats::{self, Kind, Message, po_escape};

pub(crate) fn indent_of(text: &str) -> String {
    text.lines()
        .find_map(|line| {
            let trimmed = line.trim_start();
            let indent = line.get(..line.len() - trimmed.len())?;
            (!indent.is_empty() && !trimmed.is_empty()).then(|| indent.to_owned())
        })
        .unwrap_or_else(|| "  ".to_owned())
}

pub(crate) fn json_string(value: &Value, indent: &str) -> Result<String> {
    let mut buffer = Vec::new();
    let formatter = serde_json::ser::PrettyFormatter::with_indent(indent.as_bytes());
    let mut serializer = serde_json::Serializer::with_formatter(&mut buffer, formatter);
    serde::Serialize::serialize(value, &mut serializer)?;
    let mut text = String::from_utf8(buffer)?;
    text.push('\n');
    Ok(text)
}

fn is_flat(object: &Map<String, Value>) -> bool {
    !object.is_empty()
        && object.values().all(|v| !v.is_object())
        && object.keys().any(|k| k.contains('.'))
}

pub(crate) fn insert_path(
    root: &mut Map<String, Value>,
    key: &str,
    separator: &str,
    value: Value,
    flat: bool,
) {
    if flat || separator.is_empty() || root.contains_key(key) {
        drop(root.insert(key.to_owned(), value));
        return;
    }
    let parts: Vec<&str> = key.split(separator).collect();
    let mut current = root;
    let Some((last, parents)) = parts.split_last() else {
        return;
    };
    for (index, part) in parents.iter().enumerate() {
        let blocked = current.get(*part).is_some_and(|v| !v.is_object());
        if blocked {
            let rest = parts.get(index..).map_or_default(|p| p.join(separator));
            drop(current.insert(rest, value));
            return;
        }
        let slot = current
            .entry((*part).to_owned())
            .or_insert_with(|| Value::Object(Map::new()));
        let Value::Object(next) = slot else {
            return;
        };
        current = next;
    }
    drop(current.insert((*last).to_owned(), value));
}

fn message_text(message: &Message) -> Result<String> {
    match message {
        Message::Text(text) => Ok(text.clone()),
        Message::Plural(_) => {
            bail!("this format stores plurals as separate keys or ICU messages, not as forms")
        }
    }
}

pub(crate) fn apply(
    path: &Path,
    kind: Kind,
    locale: &str,
    separator: &str,
    additions: &[(String, Message)],
    units_from: Option<&Path>,
) -> Result<()> {
    if additions.is_empty() {
        return Ok(());
    }
    let existing = if path.exists() {
        formats::read_text(path)?
    } else {
        String::new()
    };
    let updated = match kind {
        Kind::Json | Kind::Arb => json(&existing, kind, locale, separator, additions)?,
        Kind::Yaml => yaml(&existing, locale, separator, additions)?,
        Kind::Po => po(&existing, locale, additions),
        Kind::Android => android(&existing, additions),
        Kind::Strings => strings(&existing, additions)?,
        Kind::Xcstrings => xcstrings(&existing, locale, additions)?,
        Kind::Xliff => {
            let source = units_from.map(formats::read_text).transpose()?;
            xliff(&existing, additions, source.as_deref())?
        }
    };
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("cannot create {}", parent.display()))?;
    }
    crate::write::replace(path, updated).with_context(|| format!("cannot write {}", path.display()))
}

fn json(
    existing: &str,
    kind: Kind,
    locale: &str,
    separator: &str,
    additions: &[(String, Message)],
) -> Result<String> {
    let mut root: Map<String, Value> = if existing.trim().is_empty() {
        Map::new()
    } else {
        serde_json::from_str(existing).context("cannot parse the existing JSON")?
    };
    if kind == Kind::Arb && !root.contains_key("@@locale") && existing.trim().is_empty() {
        drop(root.insert("@@locale".to_owned(), Value::String(locale.to_owned())));
    }
    let wrapped = root.len() == 1 && root.get(locale).is_some_and(Value::is_object);
    let flat = kind == Kind::Arb || is_flat(&root);
    {
        let target = if wrapped {
            match root.get_mut(locale) {
                Some(Value::Object(inner)) => inner,
                _ => &mut root,
            }
        } else {
            &mut root
        };
        for (key, message) in additions {
            insert_path(
                target,
                key,
                separator,
                Value::String(message_text(message)?),
                flat,
            );
        }
    }
    json_string(&Value::Object(root), &indent_of(existing))
}

fn yaml(
    existing: &str,
    locale: &str,
    separator: &str,
    additions: &[(String, Message)],
) -> Result<String> {
    let parsed: Value = if existing.trim().is_empty() {
        Value::Object(Map::new())
    } else {
        serde_yaml_ng::from_str(existing).context("cannot parse the existing YAML")?
    };
    let Value::Object(mut root) = parsed else {
        bail!("the YAML file is not a mapping");
    };
    let wrapped = (root.len() == 1 && root.get(locale).is_some_and(Value::is_object))
        || (root.is_empty() && super::plural::is_locale(locale));
    if wrapped && root.is_empty() {
        drop(root.insert(locale.to_owned(), Value::Object(Map::new())));
    }
    {
        let target = if wrapped {
            match root.get_mut(locale) {
                Some(Value::Object(inner)) => inner,
                _ => &mut root,
            }
        } else {
            &mut root
        };
        for (key, message) in additions {
            insert_path(
                target,
                key,
                separator,
                Value::String(message_text(message)?),
                false,
            );
        }
    }
    Ok(serde_yaml_ng::to_string(&Value::Object(root))?)
}

fn po_string(keyword: &str, value: &str) -> String {
    format!("{keyword} \"{}\"\n", po_escape(value))
}

fn po(existing: &str, locale: &str, additions: &[(String, Message)]) -> String {
    let mut pending: BTreeMap<&str, &Message> =
        additions.iter().map(|(k, m)| (k.as_str(), m)).collect();
    let mut out = String::new();
    let mut cursor = 0;
    if existing.trim().is_empty() {
        out.push_str("msgid \"\"\nmsgstr \"\"\n");
        _ = writeln!(out, "\"Language: {locale}\\n\"");
        out.push_str("\"MIME-Version: 1.0\\n\"\n\"Content-Type: text/plain; charset=UTF-8\\n\"\n\"Content-Transfer-Encoding: 8bit\\n\"\n");
    }
    for block in formats::po_blocks(existing) {
        let key = block.key();
        let Some(message) = pending
            .remove(key.as_str())
            .filter(|_| !block.obsolete && block.id.is_some())
        else {
            continue;
        };
        out.push_str(existing.get(cursor..block.start).unwrap_or(""));
        let raw = existing.get(block.start..block.end).unwrap_or("");
        let mut kept = String::new();
        let mut in_str = false;
        for line in raw.split_inclusive('\n') {
            let trimmed = line.trim_start();
            if trimmed.starts_with("#,") {
                let flags: Vec<&str> = trimmed
                    .trim_start_matches("#,")
                    .split(',')
                    .map(str::trim)
                    .filter(|f| *f != "fuzzy" && !f.is_empty())
                    .collect();
                if !flags.is_empty() {
                    _ = writeln!(kept, "#, {}", flags.join(", "));
                }
                continue;
            }
            if trimmed.starts_with("msgstr") {
                in_str = true;
                continue;
            }
            if in_str && trimmed.starts_with('"') {
                continue;
            }
            in_str = false;
            if trimmed.starts_with("#|") {
                continue;
            }
            kept.push_str(line);
        }
        if !kept.ends_with('\n') {
            kept.push('\n');
        }
        kept.push_str(&po_msgstr(message));
        out.push_str(&kept);
        cursor = block.end;
        if raw.ends_with("\n\n") {
            out.push('\n');
        }
    }
    out.push_str(existing.get(cursor..).unwrap_or(""));
    for (key, message) in pending {
        if !out.ends_with("\n\n") && !out.is_empty() {
            if !out.ends_with('\n') {
                out.push('\n');
            }
            out.push('\n');
        }
        let (context, id) = key
            .split_once("::")
            .map_or((None, key), |(c, i)| (Some(c), i));
        if let Some(context) = context {
            out.push_str(&po_string("msgctxt", context));
        }
        out.push_str(&po_string("msgid", id));
        if let Message::Plural(forms) = message {
            out.push_str(&po_string(
                "msgid_plural",
                forms.get("other").map_or(id, String::as_str),
            ));
        }
        out.push_str(&po_msgstr(message));
    }
    out
}

fn po_msgstr(message: &Message) -> String {
    match message {
        Message::Text(text) => po_string("msgstr", text),
        Message::Plural(forms) => {
            let mut ordered: Vec<(&String, &String)> = forms.iter().collect();
            ordered.sort_by_key(|(k, _)| k.parse::<usize>().unwrap_or(usize::MAX));
            ordered
                .into_iter()
                .enumerate()
                .map(|(i, (_, v))| po_string(&format!("msgstr[{i}]"), v))
                .collect()
        }
    }
}

fn android_escape(text: &str) -> String {
    let escaped = quick_xml::escape::escape(text).into_owned();
    escaped
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\\\"")
        .replace("&apos;", "\\'")
        .replace('\'', "\\'")
        .replace("\\\\'", "\\'")
        .replace('\n', "\\n")
}

fn android(existing: &str, additions: &[(String, Message)]) -> String {
    let mut text = if existing.trim().is_empty() {
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<resources>\n</resources>\n".to_owned()
    } else {
        existing.to_owned()
    };
    let mut block = String::new();
    for (key, message) in additions {
        let pattern = regex::Regex::new(&format!(
            r#"(?s)<string\s+name="{}"[^>]*?(?:/>|>.*?</string>)"#,
            regex::escape(key)
        ))
        .ok();
        match message {
            Message::Text(value) => {
                let element = format!("<string name=\"{key}\">{}</string>", android_escape(value));
                if let Some(re) = pattern.as_ref().filter(|re| re.is_match(&text)) {
                    text = re.replace(&text, regex::NoExpand(&element)).into_owned();
                } else {
                    _ = writeln!(block, "    {element}");
                }
            }
            Message::Plural(forms) => {
                _ = writeln!(block, "    <plurals name=\"{key}\">");
                for category in super::plural::CATEGORIES {
                    if let Some(value) = forms.get(category) {
                        _ = writeln!(
                            block,
                            "        <item quantity=\"{category}\">{}</item>",
                            android_escape(value)
                        );
                    }
                }
                block.push_str("    </plurals>\n");
            }
        }
    }
    if let Some(at) = text.rfind("</resources>") {
        text.insert_str(at, &block);
    }
    text
}

fn strings_escape(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
}

fn strings(existing: &str, additions: &[(String, Message)]) -> Result<String> {
    let mut text = existing.to_owned();
    for (key, message) in additions {
        let value = strings_escape(&message_text(message)?);
        let line = format!("\"{}\" = \"{value}\";", strings_escape(key));
        let re = regex::Regex::new(&format!(
            r#"(?m)^\s*"{}"\s*=\s*"(?:[^"\\]|\\.)*"\s*;"#,
            regex::escape(&strings_escape(key))
        ))?;
        if re.is_match(&text) {
            text = re.replace(&text, regex::NoExpand(&line)).into_owned();
        } else {
            if !text.is_empty() && !text.ends_with('\n') {
                text.push('\n');
            }
            text.push_str(&line);
            text.push('\n');
        }
    }
    Ok(text)
}

pub(crate) fn xcode_json(value: &Value, depth: usize, out: &mut String) {
    let pad = "  ".repeat(depth + 1);
    let close = "  ".repeat(depth);
    match value {
        Value::Object(map) if map.is_empty() => {
            out.push_str("{\n\n");
            out.push_str(&close);
            out.push('}');
        }
        Value::Object(map) => {
            out.push_str("{\n");
            let count = map.len();
            for (index, (key, item)) in map.iter().enumerate() {
                _ = write!(out, "{pad}{} : ", Value::String(key.clone()));
                xcode_json(item, depth + 1, out);
                out.push_str(if index + 1 < count { ",\n" } else { "\n" });
            }
            out.push_str(&close);
            out.push('}');
        }
        Value::Array(items) if items.is_empty() => out.push_str("[]"),
        Value::Array(items) => {
            out.push_str("[\n");
            let count = items.len();
            for (index, item) in items.iter().enumerate() {
                out.push_str(&pad);
                xcode_json(item, depth + 1, out);
                out.push_str(if index + 1 < count { ",\n" } else { "\n" });
            }
            out.push_str(&close);
            out.push(']');
        }
        other => out.push_str(&other.to_string()),
    }
}

fn unit(value: &str) -> Value {
    serde_json::json!({ "stringUnit": { "state": "translated", "value": value } })
}

fn xcstrings(existing: &str, locale: &str, additions: &[(String, Message)]) -> Result<String> {
    let mut root: Value = if existing.trim().is_empty() {
        serde_json::json!({ "sourceLanguage": locale, "strings": {}, "version": "1.0" })
    } else {
        serde_json::from_str(existing).context("cannot parse the existing xcstrings")?
    };
    let strings = root
        .as_object_mut()
        .context("xcstrings root must be an object")?
        .entry("strings")
        .or_insert_with(|| Value::Object(Map::new()));
    let Value::Object(strings) = strings else {
        bail!("`strings` must be an object");
    };
    for (key, message) in additions {
        let entry = strings
            .entry(key.clone())
            .or_insert_with(|| Value::Object(Map::new()));
        let Value::Object(entry) = entry else {
            continue;
        };
        let localizations = entry
            .entry("localizations")
            .or_insert_with(|| Value::Object(Map::new()));
        let Value::Object(localizations) = localizations else {
            continue;
        };
        let value = match message {
            Message::Text(text) => unit(text),
            Message::Plural(forms) => {
                let plural: Map<String, Value> =
                    forms.iter().map(|(c, v)| (c.clone(), unit(v))).collect();
                serde_json::json!({ "variations": { "plural": plural } })
            }
        };
        drop(localizations.insert(locale.to_owned(), value));
        let sorted: BTreeMap<String, Value> = std::mem::take(localizations).into_iter().collect();
        localizations.extend(sorted);
    }
    let mut out = String::new();
    xcode_json(&root, 0, &mut out);
    out.push('\n');
    Ok(out)
}

static TARGET: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    super::message::pattern(r"(?s)<target\b[^>]*?(?:/>|>.*?</target>)")
});

static INLINE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    super::message::pattern(r"</?(?:g|x|bx|ex|bpt|ept|ph|it|sub|mrk|pc|sc|ec|sm|em|cp)\b[^<>]*>")
});

fn xliff_text(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut from = 0;
    for tag in INLINE.find_iter(value) {
        out.push_str(&quick_xml::escape::partial_escape(
            value.get(from..tag.start()).unwrap_or_default(),
        ));
        out.push_str(tag.as_str());
        from = tag.end();
    }
    out.push_str(&quick_xml::escape::partial_escape(
        value.get(from..).unwrap_or_default(),
    ));
    out
}

static SEGMENT: std::sync::LazyLock<regex::Regex> =
    std::sync::LazyLock::new(|| super::message::pattern(r"<segment\b([^>]*?)>"));

static STATE: std::sync::LazyLock<regex::Regex> =
    std::sync::LazyLock::new(|| super::message::pattern(r#"\s+state="[^"]*""#));

fn xliff_unit(text: &str, key: &str) -> Result<Option<std::ops::Range<usize>>> {
    let unit = regex::Regex::new(&format!(
        r#"(?s)<(trans-unit|unit)\b[^>]*\bid="{}"[^>]*>.*?</(?:trans-unit|unit)>"#,
        regex::escape(key)
    ))?;
    Ok(unit.find(text).map(|found| found.range()))
}

fn line_start(text: &str, at: usize) -> usize {
    text.get(..at)
        .and_then(|before| before.rfind('\n'))
        .map_or(0, |newline| newline + 1)
}

fn indentation(text: &str, at: usize) -> &str {
    let start = line_start(text, at);
    let line = text.get(start..at).unwrap_or("");
    if line.trim().is_empty() { line } else { "" }
}

fn add_xliff_unit(text: &mut String, key: &str, source: &str) -> Result<std::ops::Range<usize>> {
    let Some(range) = xliff_unit(source, key)? else {
        bail!("no unit `{key}` in the XLIFF file or its source file");
    };
    let block = source.get(range.clone()).unwrap_or_default();
    let indent = indentation(source, range.start);
    let last = ["</trans-unit>", "</unit>"]
        .iter()
        .filter_map(|close| text.rfind(close).map(|at| at + close.len()))
        .max();
    let closing = ["</body>", "</file>"]
        .iter()
        .find_map(|close| text.rfind(close));
    let (at, insert) = match (last, closing) {
        (Some(at), _) => (at, format!("\n{indent}{block}")),
        (None, Some(at)) => {
            let start = line_start(text, at);
            let at = if text.get(start..at).is_some_and(|l| l.trim().is_empty()) {
                start
            } else {
                at
            };
            (at, format!("{indent}{block}\n"))
        }
        (None, None) => bail!("the XLIFF file has no <body> or <file> to add `{key}` to"),
    };
    text.insert_str(at, &insert);
    let start = at + insert.len() - block.len() - usize::from(insert.ends_with('\n'));
    Ok(start..start + block.len())
}

fn xliff(existing: &str, additions: &[(String, Message)], source: Option<&str>) -> Result<String> {
    let mut text = existing.to_owned();
    for (key, message) in additions {
        let value = xliff_text(&message_text(message)?);
        let range = match (xliff_unit(&text, key)?, source) {
            (Some(range), _) => range,
            (None, Some(source)) => add_xliff_unit(&mut text, key, source)?,
            (None, None) => {
                bail!("no unit `{key}` in the XLIFF file; XLIFF translations need the source unit")
            }
        };
        let block = text.get(range.clone()).unwrap_or_default().to_owned();
        let version_two = block.starts_with("<unit");
        let target = if version_two {
            format!("<target>{value}</target>")
        } else {
            format!("<target state=\"translated\">{value}</target>")
        };
        let target_re = &*TARGET;
        let updated = if target_re.is_match(&block) {
            target_re
                .replace(&block, regex::NoExpand(&target))
                .into_owned()
        } else if let Some(at) = block.find("</source>") {
            let after = at + "</source>".len();
            let indent = indentation(
                &block,
                block
                    .get(..at)
                    .and_then(|b| b.rfind("<source"))
                    .unwrap_or(0),
            );
            let mut b = block.clone();
            let separator = if block.contains('\n') && !indent.is_empty() {
                format!("\n{indent}")
            } else {
                String::new()
            };
            b.insert_str(after, &format!("{separator}{target}"));
            b
        } else {
            bail!("unit `{key}` has no <source>");
        };
        let updated = if version_two {
            SEGMENT
                .replace(&updated, |found: &regex::Captures<'_>| {
                    let attributes = STATE.replace(found.get(1).map_or("", |m| m.as_str()), "");
                    format!("<segment{attributes} state=\"translated\">")
                })
                .into_owned()
        } else {
            updated
        };
        text.replace_range(range, &updated);
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::{android, json, po, strings, xcstrings, xliff};
    use crate::i18n::formats::{Kind, Message, parse};

    fn text(s: &str) -> Message {
        Message::Text(s.to_owned())
    }

    #[test]
    fn json_nested_flat_and_wrapped() {
        let out = json(
            "{\n    \"a\": {\n        \"b\": \"B\"\n    }\n}\n",
            Kind::Json,
            "fr",
            ".",
            &[("a.c".into(), text("C")), ("d".into(), text("D"))],
        )
        .unwrap();
        assert_eq!(
            out,
            "{\n    \"a\": {\n        \"b\": \"B\",\n        \"c\": \"C\"\n    },\n    \"d\": \"D\"\n}\n",
            "{out}"
        );
        let flat = json(
            "{\"a.b\": \"x\"}",
            Kind::Json,
            "fr",
            ".",
            &[("a.c".into(), text("y"))],
        )
        .unwrap();
        assert!(flat.contains("\"a.c\": \"y\""), "{flat}");
        let wrapped = json(
            "{\"fr\": {\"a\": \"x\"}}",
            Kind::Json,
            "fr",
            ".",
            &[("b".into(), text("y"))],
        )
        .unwrap();
        assert!(
            wrapped.contains("\"b\": \"y\"") && wrapped.starts_with("{\n  \"fr\""),
            "{wrapped}"
        );
    }

    #[test]
    fn po_fills_and_appends() {
        let src = "msgid \"\"\nmsgstr \"\"\n\"Language: fr\\n\"\n\n#, fuzzy\nmsgid \"Hello\"\nmsgstr \"\"\n\nmsgid \"Bye\"\nmsgstr \"Au revoir\"\n";
        let out = po(
            src,
            "fr",
            &[
                ("Hello".into(), text("Bonjour")),
                ("New".into(), text("Nouveau")),
            ],
        );
        let doc = parse(Kind::Po, &out, Some("fr"), ".");
        let entries = &doc.locales["fr"].entries;
        assert_eq!(entries.len(), 3, "{out}");
        assert_eq!(entries[0].message, text("Bonjour"), "{out}");
        assert!(!entries[0].fuzzy, "{out}");
        assert_eq!(entries[2].key, "New", "{out}");
    }

    #[test]
    fn android_strings_xcstrings_xliff() {
        let out = android(
            "<resources>\n    <string name=\"a\">A</string>\n</resources>\n",
            &[
                ("b".into(), text("It's <b>x</b>")),
                ("a".into(), text("AA")),
            ],
        );
        assert!(
            out.contains("<string name=\"b\">It\\'s <b>x</b></string>"),
            "{out}"
        );
        assert!(out.contains("<string name=\"a\">AA</string>"), "{out}");
        let s = strings(
            "\"a\" = \"A\";\n",
            &[("a".into(), text("Z")), ("b".into(), text("Q \"x\""))],
        )
        .unwrap();
        assert_eq!(s, "\"a\" = \"Z\";\n\"b\" = \"Q \\\"x\\\"\";\n", "{s}");
        let xc = xcstrings(
            "{\"sourceLanguage\":\"en\",\"strings\":{\"Hi\":{}},\"version\":\"1.0\"}",
            "de",
            &[
                ("Hi".into(), text("Hallo")),
                (
                    "n".into(),
                    Message::Plural(BTreeMap::from([
                        ("one".into(), "1".into()),
                        ("other".into(), "n".into()),
                    ])),
                ),
            ],
        )
        .unwrap();
        let doc = parse(Kind::Xcstrings, &xc, None, ".");
        assert_eq!(doc.locales["de"].entries.len(), 2, "{xc}");
        assert!(xc.contains("\"sourceLanguage\" : \"en\""), "{xc}");
        let partial = xcstrings(
            "{\"sourceLanguage\":\"en\",\"strings\":{\"Hi\":{},\"Later\":{}},\"version\":\"1.0\"}",
            "de",
            &[("Hi".into(), text("Hallo"))],
        )
        .unwrap();
        assert!(
            partial.contains("    \"Later\" : {\n\n    }\n"),
            "{partial}"
        );
        let reread = parse(Kind::Xcstrings, &partial, None, ".");
        assert_eq!(reread.locales["de"].entries.len(), 1, "{partial}");
        let xl = xliff("<xliff><file source-language=\"en\" target-language=\"fr\"><body><trans-unit id=\"a\"><source>A &amp; B</source></trans-unit></body></file></xliff>", &[("a".into(), text("A & B fr"))], None).unwrap();
        assert!(
            xl.contains("<target state=\"translated\">A &amp; B fr</target>"),
            "{xl}"
        );
    }

    #[test]
    fn xliff_adds_a_missing_unit_from_its_source_file() {
        let source = "<xliff version=\"1.2\"><file source-language=\"en\"><body>\n      <trans-unit id=\"a\">\n        <source>A</source>\n        <note>n</note>\n      </trans-unit>\n      <trans-unit id=\"b\">\n        <source>Hi <x id=\"NAME\"/> &amp; bye</source>\n      </trans-unit>\n    </body></file></xliff>\n";
        let target = "<xliff version=\"1.2\"><file source-language=\"en\" target-language=\"fr\"><body>\n      <trans-unit id=\"a\">\n        <source>A</source>\n        <target state=\"translated\">A fr</target>\n      </trans-unit>\n    </body></file></xliff>\n";
        let written = xliff(
            target,
            &[("b".into(), text("Salut <x id=\"NAME\"/> & au revoir"))],
            Some(source),
        )
        .unwrap();
        assert!(
            written.contains("      </trans-unit>\n      <trans-unit id=\"b\">\n        <source>Hi <x id=\"NAME\"/> &amp; bye</source>\n        <target state=\"translated\">Salut <x id=\"NAME\"/> &amp; au revoir</target>\n      </trans-unit>\n    </body>"),
            "{written}"
        );
        let doc = parse(Kind::Xliff, &written, None, ".");
        assert_eq!(doc.locales["fr"].entries.len(), 2, "{written}");
        let missing = xliff(target, &[("c".into(), text("C"))], Some(source)).unwrap_err();
        assert!(missing.to_string().contains("no unit `c`"), "{missing}");

        let source = "<xliff version=\"2.0\" srcLang=\"en\"><file id=\"f\">\n    <unit id=\"a\">\n      <segment>\n        <source>A</source>\n      </segment>\n    </unit>\n  </file></xliff>\n";
        let empty = "<xliff version=\"2.0\" srcLang=\"en\" trgLang=\"de\"><file id=\"f\">\n  </file></xliff>\n";
        let written = xliff(empty, &[("a".into(), text("A de"))], Some(source)).unwrap();
        assert!(
            written.contains("    <unit id=\"a\">\n      <segment state=\"translated\">\n        <source>A</source>\n        <target>A de</target>\n      </segment>\n    </unit>\n  </file>"),
            "{written}"
        );
        let doc = parse(Kind::Xliff, &written, None, ".");
        assert_eq!(doc.locales["de"].entries.len(), 1, "{written}");
    }
}
