use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::path::Path;

use anyhow::{Context, Result};
use quick_xml::events::{BytesStart, Event};
use quick_xml::reader::Reader;
use serde::Serialize;
use serde::de::{Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};

use super::plural;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Kind {
    Json,
    Yaml,
    Po,
    Arb,
    Xliff,
    Android,
    Strings,
    Xcstrings,
}

impl Kind {
    pub(crate) fn from_path(path: &Path) -> Option<Self> {
        let name = path.file_name()?.to_str()?;
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        Some(match ext.as_str() {
            "json" => Self::Json,
            "yml" | "yaml" => Self::Yaml,
            "po" | "pot" => Self::Po,
            "arb" => Self::Arb,
            "xlf" | "xliff" => Self::Xliff,
            "strings" => Self::Strings,
            "xcstrings" => Self::Xcstrings,
            "xml"
                if name == "strings.xml"
                    || path
                        .parent()
                        .and_then(Path::file_name)
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n == "values" || n.starts_with("values-")) =>
            {
                Self::Android
            }
            _ => return None,
        })
    }

    pub(crate) const fn multi_locale(self) -> bool {
        matches!(self, Self::Xliff | Self::Xcstrings)
    }

    pub(crate) const fn key_based(self) -> bool {
        matches!(
            self,
            Self::Json | Self::Yaml | Self::Arb | Self::Android | Self::Strings
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(untagged)]
pub(crate) enum Message {
    Text(String),
    Plural(BTreeMap<String, String>),
}

impl Message {
    pub(crate) fn texts(&self) -> Vec<&str> {
        match self {
            Self::Text(text) => vec![text.as_str()],
            Self::Plural(forms) => forms.values().map(String::as_str).collect(),
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        match self {
            Self::Text(text) => text.trim().is_empty(),
            Self::Plural(forms) => forms.is_empty() || forms.values().any(|v| v.trim().is_empty()),
        }
    }

    pub(crate) fn display(&self) -> String {
        match self {
            Self::Text(text) => text.clone(),
            Self::Plural(forms) => forms
                .iter()
                .map(|(k, v)| format!("{k}: {v}"))
                .collect::<Vec<_>>()
                .join(" | "),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Entry {
    pub(crate) key: String,
    pub(crate) message: Message,
    pub(crate) line: usize,
    pub(crate) reference: Option<Message>,
    pub(crate) fuzzy: bool,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Catalog {
    pub(crate) entries: Vec<Entry>,
    pub(crate) duplicates: Vec<(String, usize)>,
    pub(crate) errors: Vec<(usize, String)>,
    pub(crate) nplurals: Option<usize>,
}

impl Catalog {
    fn push(&mut self, key: String, message: Message, line: usize) {
        self.entries.push(Entry {
            key,
            message,
            line,
            reference: None,
            fuzzy: false,
        });
    }
}

#[derive(Debug, Default)]
pub(crate) struct Document {
    pub(crate) locales: BTreeMap<String, Catalog>,
    pub(crate) source_locale: Option<String>,
    pub(crate) error: Option<(usize, String)>,
}

pub(crate) fn read_text(path: &Path) -> Result<String> {
    let bytes = std::fs::read(path).with_context(|| format!("cannot read {}", path.display()))?;
    Ok(decode(&bytes))
}

pub(crate) fn decode(bytes: &[u8]) -> String {
    let utf16 = |rest: &[u8], le: bool| {
        let units: Vec<u16> = rest
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| {
                if le {
                    u16::from_le_bytes(*pair)
                } else {
                    u16::from_be_bytes(*pair)
                }
            })
            .collect();
        String::from_utf16_lossy(&units)
    };
    match bytes {
        [0xFF, 0xFE, rest @ ..] => utf16(rest, true),
        [0xFE, 0xFF, rest @ ..] => utf16(rest, false),
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    }
}

pub(crate) fn parse(kind: Kind, text: &str, locale: Option<&str>, separator: &str) -> Document {
    match kind {
        Kind::Json | Kind::Arb => tree(kind, text, locale, separator, true),
        Kind::Yaml => tree(kind, text, locale, separator, false),
        Kind::Po => single(locale, po(text)),
        Kind::Xliff => xliff(text),
        Kind::Android => single(locale, android(text)),
        Kind::Strings => single(locale, strings(text)),
        Kind::Xcstrings => xcstrings(text),
    }
}

fn single(locale: Option<&str>, catalog: Catalog) -> Document {
    let mut doc = Document::default();
    drop(doc.locales.insert(locale.unwrap_or("").to_owned(), catalog));
    doc
}

pub(crate) fn line_at(text: &str, offset: usize) -> usize {
    text.as_bytes()
        .get(..offset.min(text.len()))
        .map_or(1, |prefix| memchr::memchr_iter(b'\n', prefix).count() + 1)
}

#[derive(Debug, Clone)]
pub(crate) enum Node {
    Str(String),
    Map(Vec<(String, Self)>),
    Seq(Vec<Self>),
    Other(String),
}

impl<'de> Deserialize<'de> for Node {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(NodeVisitor)
    }
}

#[derive(Debug, Clone, Copy)]
struct NodeVisitor;

impl<'de> Visitor<'de> for NodeVisitor {
    type Value = Node;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a translation value")
    }
    fn visit_str<E>(self, v: &str) -> Result<Node, E> {
        Ok(Node::Str(v.to_owned()))
    }
    fn visit_string<E>(self, v: String) -> Result<Node, E> {
        Ok(Node::Str(v))
    }
    fn visit_bool<E>(self, v: bool) -> Result<Node, E> {
        Ok(Node::Other(v.to_string()))
    }
    fn visit_i64<E>(self, v: i64) -> Result<Node, E> {
        Ok(Node::Other(v.to_string()))
    }
    fn visit_u64<E>(self, v: u64) -> Result<Node, E> {
        Ok(Node::Other(v.to_string()))
    }
    fn visit_f64<E>(self, v: f64) -> Result<Node, E> {
        Ok(Node::Other(v.to_string()))
    }
    fn visit_unit<E>(self) -> Result<Node, E> {
        Ok(Node::Other(String::new()))
    }
    fn visit_none<E>(self) -> Result<Node, E> {
        Ok(Node::Other(String::new()))
    }
    fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<Node, D::Error> {
        Node::deserialize(d)
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Node, A::Error> {
        let mut items = Vec::new();
        while let Some(item) = seq.next_element::<Node>()? {
            items.push(item);
        }
        Ok(Node::Seq(items))
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Node, A::Error> {
        let mut items = Vec::new();
        while let Some(key) = map.next_key::<KeyText>()? {
            items.push((key.0, map.next_value::<Node>()?));
        }
        Ok(Node::Map(items))
    }
}

#[derive(Debug)]
struct KeyText(String);

impl<'de> Deserialize<'de> for KeyText {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        match Node::deserialize(deserializer)? {
            Node::Str(s) | Node::Other(s) => Ok(Self(s)),
            Node::Map(_) | Node::Seq(_) => Ok(Self(String::from("?"))),
        }
    }
}

pub(crate) fn parse_node(text: &str, json: bool) -> std::result::Result<Node, (usize, String)> {
    if text.trim().is_empty() {
        return Ok(Node::Map(Vec::new()));
    }
    if json {
        serde_json::from_str::<Node>(text).map_err(|e| (e.line(), e.to_string()))
    } else {
        serde_yaml_ng::from_str::<Node>(text)
            .map_err(|e| (e.location().map_or(1, |l| l.line()), e.to_string()))
    }
}

fn tree(kind: Kind, text: &str, locale: Option<&str>, separator: &str, json: bool) -> Document {
    let mut doc = Document::default();
    let node = match parse_node(text, json) {
        Ok(node) => node,
        Err(error) => {
            doc.error = Some(error);
            return doc;
        }
    };
    let lines = if json {
        json_lines(text, separator)
    } else {
        yaml_lines(text, separator)
    };
    let Node::Map(top) = node else {
        doc.error = Some((1, "the top level must be an object of keys".to_owned()));
        return doc;
    };
    let all_locales = !top.is_empty()
        && top
            .iter()
            .all(|(k, v)| plural::is_locale(k) && matches!(v, Node::Map(_)));
    let wrapped = match (locale, top.as_slice()) {
        (Some(hint), [(key, Node::Map(_))])
            if key.eq_ignore_ascii_case(hint)
                || key
                    .replace('_', "-")
                    .eq_ignore_ascii_case(&hint.replace('_', "-")) =>
        {
            Some(key.clone())
        }
        _ => None,
    };
    if kind == Kind::Arb {
        let locale = top
            .iter()
            .find(|(k, _)| k == "@@locale")
            .and_then(|(_, v)| match v {
                Node::Str(s) => Some(s.clone()),
                _ => None,
            })
            .or_else(|| locale.map(str::to_owned))
            .unwrap_or_default();
        let mut catalog = Catalog::default();
        let mut seen = HashMap::new();
        for (key, value) in top {
            if key.starts_with('@') {
                continue;
            }
            let line = lookup(&lines, &key, &mut seen);
            let message = match value {
                Node::Str(s) | Node::Other(s) => s,
                Node::Map(_) | Node::Seq(_) => String::new(),
            };
            if seen.get(&key).copied().unwrap_or(0) > 1 {
                catalog.duplicates.push((key, line));
            } else {
                catalog.push(key, Message::Text(message), line);
            }
        }
        drop(doc.locales.insert(locale, catalog));
        return doc;
    }
    if locale.is_none() && all_locales {
        for (code, value) in top {
            let mut catalog = Catalog::default();
            let mut seen = HashMap::new();
            flatten(&value, &code, separator, &lines, &mut seen, &mut catalog);
            for entry in &mut catalog.entries {
                entry.key = entry
                    .key
                    .strip_prefix(&format!("{code}{separator}"))
                    .unwrap_or(&entry.key)
                    .to_owned();
            }
            for dup in &mut catalog.duplicates {
                dup.0 = dup
                    .0
                    .strip_prefix(&format!("{code}{separator}"))
                    .unwrap_or(&dup.0)
                    .to_owned();
            }
            drop(doc.locales.insert(code, catalog));
        }
        return doc;
    }
    let mut catalog = Catalog::default();
    let mut seen = HashMap::new();
    let root = Node::Map(top);
    match &wrapped {
        Some(prefix) => {
            if let Node::Map(items) = &root
                && let Some((_, inner)) = items.first()
            {
                flatten(inner, prefix, separator, &lines, &mut seen, &mut catalog);
            }
            let strip = format!("{prefix}{separator}");
            for entry in &mut catalog.entries {
                entry.key = entry
                    .key
                    .strip_prefix(&strip)
                    .unwrap_or(&entry.key)
                    .to_owned();
            }
            for dup in &mut catalog.duplicates {
                dup.0 = dup.0.strip_prefix(&strip).unwrap_or(&dup.0).to_owned();
            }
        }
        None => flatten(&root, "", separator, &lines, &mut seen, &mut catalog),
    }
    drop(doc.locales.insert(locale.unwrap_or("").to_owned(), catalog));
    doc
}

fn lookup(
    lines: &HashMap<String, Vec<usize>>,
    key: &str,
    seen: &mut HashMap<String, usize>,
) -> usize {
    let count = seen.entry(key.to_owned()).or_default();
    *count += 1;
    lines
        .get(key)
        .and_then(|found| found.get(*count - 1).or_else(|| found.last()))
        .copied()
        .unwrap_or(1)
}

fn flatten(
    node: &Node,
    prefix: &str,
    separator: &str,
    lines: &HashMap<String, Vec<usize>>,
    seen: &mut HashMap<String, usize>,
    catalog: &mut Catalog,
) {
    let join = |key: &str| {
        if prefix.is_empty() {
            key.to_owned()
        } else {
            format!("{prefix}{separator}{key}")
        }
    };
    match node {
        Node::Map(items) => {
            for (key, value) in items {
                let path = join(key);
                let line = lookup(lines, &path, seen);
                if seen.get(&path).copied().unwrap_or(0) > 1 {
                    catalog.duplicates.push((path, line));
                    continue;
                }
                match value {
                    Node::Str(s) | Node::Other(s) => {
                        catalog.push(path, Message::Text(s.clone()), line);
                    }
                    Node::Map(_) | Node::Seq(_) => {
                        flatten(value, &path, separator, lines, seen, catalog);
                    }
                }
            }
        }
        Node::Seq(items) => {
            for (index, value) in items.iter().enumerate() {
                let path = join(&index.to_string());
                let line = lines
                    .get(prefix)
                    .and_then(|l| l.first())
                    .copied()
                    .unwrap_or(1);
                match value {
                    Node::Str(s) | Node::Other(s) => {
                        catalog.push(path, Message::Text(s.clone()), line);
                    }
                    Node::Map(_) | Node::Seq(_) => {
                        flatten(value, &path, separator, lines, seen, catalog);
                    }
                }
            }
        }
        Node::Str(_) | Node::Other(_) => {}
    }
}

pub(crate) fn json_lines(text: &str, separator: &str) -> HashMap<String, Vec<usize>> {
    let bytes = text.as_bytes();
    let mut out: HashMap<String, Vec<usize>> = HashMap::new();
    let mut stack: Vec<(bool, Option<String>)> = Vec::new();
    let mut pending: Option<String> = None;
    let mut line = 1;
    let mut at = 0;
    while let Some(&b) = bytes.get(at) {
        match b {
            b'\n' => line += 1,
            b'"' => {
                let start = at + 1;
                at += 1;
                while let Some(&c) = bytes.get(at) {
                    match c {
                        b'\\' => at += 1,
                        b'"' => break,
                        b'\n' => line += 1,
                        _ => {}
                    }
                    at += 1;
                }
                let raw = text.get(start..at).unwrap_or("");
                let mut look = at + 1;
                while bytes.get(look).is_some_and(u8::is_ascii_whitespace) {
                    look += 1;
                }
                if bytes.get(look) == Some(&b':') && stack.last().is_some_and(|(object, _)| *object)
                {
                    let key = serde_json::from_str::<String>(&format!("\"{raw}\""))
                        .unwrap_or_else(|_| raw.to_owned());
                    let parent = stack
                        .iter()
                        .filter_map(|(_, k)| k.as_deref())
                        .collect::<Vec<_>>();
                    let mut path = parent.join(separator);
                    if !path.is_empty() {
                        path.push_str(separator);
                    }
                    path.push_str(&key);
                    out.entry(path).or_default().push(line);
                    pending = Some(key);
                }
            }
            b'{' | b'[' => {
                let key = pending.take();
                let key = if stack.last().is_some_and(|(object, _)| !*object) {
                    Some(String::from("#"))
                } else {
                    key
                };
                stack.push((b == b'{', if stack.is_empty() { None } else { key }));
            }
            b'}' | b']' => {
                drop(stack.pop());
                pending = None;
            }
            b',' => pending = None,
            _ => {}
        }
        at += 1;
    }
    out
}

pub(crate) fn yaml_lines(text: &str, separator: &str) -> HashMap<String, Vec<usize>> {
    let mut out: HashMap<String, Vec<usize>> = HashMap::new();
    let mut stack: Vec<(usize, String)> = Vec::new();
    let mut block_indent: Option<usize> = None;
    for (index, raw) in text.lines().enumerate() {
        let trimmed = raw.trim_start();
        let indent = raw.len() - trimmed.len();
        if let Some(block) = block_indent {
            if trimmed.is_empty() || indent > block {
                continue;
            }
            block_indent = None;
        }
        if trimmed.is_empty()
            || trimmed.starts_with('#')
            || trimmed.starts_with("---")
            || trimmed.starts_with("- ")
        {
            continue;
        }
        let Some((key, rest)) = yaml_key(trimmed) else {
            continue;
        };
        while stack.last().is_some_and(|(i, _)| *i >= indent) {
            drop(stack.pop());
        }
        let mut path: Vec<&str> = stack.iter().map(|(_, k)| k.as_str()).collect();
        path.push(&key);
        out.entry(path.join(separator)).or_default().push(index + 1);
        let value = rest.trim();
        if value.is_empty() || value.starts_with('&') {
            stack.push((indent, key));
        } else if value.starts_with('|') || value.starts_with('>') {
            block_indent = Some(indent);
        }
    }
    out
}

fn yaml_key(line: &str) -> Option<(String, &str)> {
    if let Some(quote) = line.chars().next().filter(|c| *c == '"' || *c == '\'') {
        let end = line.get(1..)?.find(quote)? + 1;
        let key = line.get(1..end)?.to_owned();
        let rest = line.get(end + 1..)?.trim_start().strip_prefix(':')?;
        return Some((key, rest));
    }
    let mut search = 0;
    while let Some(found) = line.get(search..)?.find(':') {
        let at = search + found;
        let after = line.get(at + 1..)?;
        if after.is_empty() || after.starts_with(' ') || after.starts_with('\t') {
            let key = line.get(..at)?.trim();
            if key.is_empty() || key.starts_with('{') || key.starts_with('[') {
                return None;
            }
            return Some((key.to_owned(), after));
        }
        search = at + 1;
    }
    None
}

fn po_unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
    out
}

pub(crate) fn po_escape(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
        .replace('\t', "\\t")
}

#[derive(Debug, Default)]
pub(crate) struct PoBlock {
    pub(crate) context: Option<String>,
    pub(crate) id: Option<String>,
    pub(crate) plural_id: Option<String>,
    pub(crate) strs: BTreeMap<usize, String>,
    pub(crate) fuzzy: bool,
    pub(crate) obsolete: bool,
    pub(crate) line: usize,
    pub(crate) start: usize,
    pub(crate) end: usize,
}

impl PoBlock {
    pub(crate) fn key(&self) -> String {
        let id = self.id.clone().unwrap_or_default();
        match &self.context {
            Some(ctx) => format!("{ctx}::{id}"),
            None => id,
        }
    }
}

pub(crate) fn po_blocks(text: &str) -> Vec<PoBlock> {
    let mut blocks = Vec::new();
    let mut block = PoBlock::default();
    let mut target: Option<(u8, usize)> = None;
    let mut offset = 0;
    let mut has_content = false;
    for (index, line) in text.split_inclusive('\n').enumerate() {
        let line_start = offset;
        offset += line.len();
        let trimmed = line.trim();
        let flush = |block: &mut PoBlock, blocks: &mut Vec<PoBlock>, end: usize| {
            let mut done = std::mem::take(block);
            done.end = end;
            blocks.push(done);
        };
        if trimmed.is_empty() {
            if has_content {
                flush(&mut block, &mut blocks, line_start);
                has_content = false;
            }
            target = None;
            continue;
        }
        let starts_new = (trimmed.starts_with("msgid ")
            || trimmed.starts_with("msgctxt ")
            || trimmed.starts_with('#'))
            && !block.strs.is_empty()
            && !trimmed.starts_with("msgid_plural");
        if starts_new {
            flush(&mut block, &mut blocks, line_start);
            has_content = false;
        }
        if !has_content {
            block.start = line_start;
            block.line = index + 1;
            has_content = true;
        }
        let (content, obsolete) = trimmed
            .strip_prefix("#~")
            .map_or((trimmed, false), |rest| (rest.trim_start(), true));
        if obsolete {
            block.obsolete = true;
        } else if let Some(flags) = trimmed.strip_prefix("#,") {
            if flags.split(',').any(|f| f.trim() == "fuzzy") {
                block.fuzzy = true;
            }
            continue;
        } else if trimmed.starts_with('#') {
            continue;
        }
        let quoted = |s: &str| {
            let s = s.trim();
            s.strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .map(po_unescape)
        };
        if let Some(rest) = content.strip_prefix("msgctxt ") {
            block.context = quoted(rest);
            target = Some((0, 0));
        } else if let Some(rest) = content.strip_prefix("msgid_plural ") {
            block.plural_id = quoted(rest);
            target = Some((2, 0));
        } else if let Some(rest) = content.strip_prefix("msgid ") {
            block.id = quoted(rest);
            block.line = index + 1;
            target = Some((1, 0));
        } else if let Some(rest) = content.strip_prefix("msgstr[") {
            let (n, rest) = rest.split_once(']').unwrap_or(("0", rest));
            let n = n.parse().unwrap_or(0);
            drop(block.strs.insert(n, quoted(rest).unwrap_or_default()));
            target = Some((3, n));
        } else if let Some(rest) = content.strip_prefix("msgstr ") {
            drop(block.strs.insert(0, quoted(rest).unwrap_or_default()));
            target = Some((3, 0));
        } else if content.starts_with('"') {
            let piece = quoted(content).unwrap_or_default();
            match target {
                Some((0, _)) => block.context.get_or_insert_default().push_str(&piece),
                Some((1, _)) => block.id.get_or_insert_default().push_str(&piece),
                Some((2, _)) => block.plural_id.get_or_insert_default().push_str(&piece),
                Some((3, n)) => block.strs.entry(n).or_default().push_str(&piece),
                _ => {}
            }
        }
    }
    if has_content {
        block.end = text.len();
        blocks.push(block);
    }
    blocks
}

fn po(text: &str) -> Catalog {
    let mut catalog = Catalog::default();
    let mut seen: HashMap<String, usize> = HashMap::new();
    for block in po_blocks(text) {
        if block.obsolete {
            continue;
        }
        let Some(id) = block.id.clone() else {
            continue;
        };
        if id.is_empty() && block.context.is_none() {
            let header = block.strs.get(&0).cloned().unwrap_or_default();
            catalog.nplurals = header
                .lines()
                .find_map(|l| l.trim().strip_prefix("Plural-Forms:"))
                .and_then(|l| {
                    l.split(';')
                        .find_map(|p| p.trim().strip_prefix("nplurals="))
                })
                .and_then(|n| n.trim().parse().ok());
            continue;
        }
        let key = block.key();
        if seen.insert(key.clone(), block.line).is_some() {
            catalog.duplicates.push((key, block.line));
            continue;
        }
        let (message, reference) = match &block.plural_id {
            Some(plural) => (
                Message::Plural(
                    block
                        .strs
                        .iter()
                        .map(|(n, s)| (n.to_string(), s.clone()))
                        .collect(),
                ),
                Message::Plural(BTreeMap::from([
                    ("one".to_owned(), id),
                    ("other".to_owned(), plural.clone()),
                ])),
            ),
            None => (
                Message::Text(block.strs.get(&0).cloned().unwrap_or_default()),
                Message::Text(id),
            ),
        };
        catalog.entries.push(Entry {
            key,
            message,
            line: block.line,
            reference: Some(reference),
            fuzzy: block.fuzzy,
        });
    }
    catalog
}

fn attr(start: &BytesStart<'_>, name: &str) -> Option<String> {
    start
        .attributes()
        .flatten()
        .find(|a| a.key.as_ref() == name || a.key.local_name().as_ref() == name)
        .and_then(|a| {
            a.normalized_value(quick_xml::XmlVersion::Implicit1_0)
                .ok()
                .map(std::borrow::Cow::into_owned)
        })
}

fn xml_unescape(raw: &str) -> String {
    quick_xml::escape::unescape(raw).map_or_else(|_| raw.to_owned(), std::borrow::Cow::into_owned)
}

fn position(reader: &Reader<&[u8]>) -> usize {
    usize::try_from(reader.buffer_position()).unwrap_or(usize::MAX)
}

#[expect(
    clippy::too_many_lines,
    reason = "handles XLIFF 1.2 and 2.0 events in a single streaming pass"
)]
fn xliff(text: &str) -> Document {
    let mut doc = Document::default();
    let mut reader = Reader::from_str(text);
    let mut source_locale = String::new();
    let mut target_locale = String::new();
    let mut unit: Option<(String, usize, Option<String>)> = None;
    let mut source_text: Option<String> = None;
    let mut target_text: Option<String> = None;
    let mut capture: Option<(String, usize)> = None;
    let mut source_seen: HashMap<String, usize> = HashMap::new();
    let mut src = Catalog::default();
    let mut tgt = Catalog::default();
    loop {
        let before = position(&reader);
        let event = match reader.read_event() {
            Ok(event) => event,
            Err(error) => {
                doc.error = Some((line_at(text, position(&reader)), error.to_string()));
                break;
            }
        };
        match event {
            Event::Eof => break,
            Event::Start(start) if capture.is_none() => {
                let local = start.local_name().as_ref().to_owned();
                match local.as_str() {
                    "xliff" => {
                        if let Some(l) = attr(&start, "srcLang") {
                            source_locale = l;
                        }
                        if let Some(l) = attr(&start, "trgLang") {
                            target_locale = l;
                        }
                    }
                    "file" => {
                        if let Some(l) = attr(&start, "source-language") {
                            source_locale = l;
                        }
                        if let Some(l) = attr(&start, "target-language") {
                            target_locale = l;
                        }
                    }
                    "trans-unit" | "unit" => {
                        let id = attr(&start, "id")
                            .or_else(|| attr(&start, "resname"))
                            .unwrap_or_default();
                        unit = Some((id, line_at(text, before), None));
                        source_text = None;
                        target_text = None;
                    }
                    "segment" => {
                        if let (Some(u), Some(state)) = (unit.as_mut(), attr(&start, "state")) {
                            u.2 = Some(state);
                        }
                    }
                    "source" | "target" if unit.is_some() => {
                        if local == "target"
                            && let (Some(u), Some(state)) = (unit.as_mut(), attr(&start, "state"))
                        {
                            u.2 = Some(state);
                        }
                        capture = Some((local, position(&reader)));
                    }
                    _ => {}
                }
            }
            Event::Empty(start) if capture.is_none() && unit.is_some() => {
                match start.local_name().as_ref() {
                    "source" => source_text = Some(String::new()),
                    "target" => target_text = Some(String::new()),
                    _ => {}
                }
            }
            Event::End(end) => {
                let local = end.local_name().as_ref().to_owned();
                if let Some((name, from)) = &capture {
                    if *name == local {
                        let to = before;
                        let inner = text.get(*from..to).unwrap_or("");
                        let value = xml_unescape(inner);
                        if local == "source" {
                            source_text = Some(value);
                        } else {
                            target_text = Some(value);
                        }
                        capture = None;
                    }
                    continue;
                }
                if (local == "trans-unit" || local == "unit")
                    && let Some((id, line, state)) = unit.take()
                {
                    if source_seen.insert(id.clone(), line).is_some() {
                        src.duplicates.push((id, line));
                        continue;
                    }
                    let source_message = source_text.take().map(Message::Text);
                    if let Some(message) = &source_message {
                        src.push(id.clone(), message.clone(), line);
                    }
                    if let Some(target) = target_text.take() {
                        let fuzzy = state.as_deref().is_some_and(|s| {
                            matches!(
                                s,
                                "new"
                                    | "needs-translation"
                                    | "needs-review-translation"
                                    | "needs-adaptation"
                                    | "needs-l10n"
                                    | "initial"
                            )
                        });
                        tgt.entries.push(Entry {
                            key: id,
                            message: Message::Text(target),
                            line,
                            reference: source_message,
                            fuzzy,
                        });
                    }
                }
            }
            _ => {}
        }
    }
    doc.source_locale = (!source_locale.is_empty()).then(|| source_locale.clone());
    drop(doc.locales.insert(source_locale, src));
    if !target_locale.is_empty() {
        drop(doc.locales.insert(target_locale, tgt));
    }
    doc
}

pub(crate) fn android_unescape(raw: &str) -> String {
    let text = xml_unescape(raw);
    let trimmed = text.trim();
    let text = trimmed
        .strip_prefix('"')
        .and_then(|t| t.strip_suffix('"'))
        .unwrap_or(&text);
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('u') => {
                let hex: String = chars.by_ref().take(4).collect();
                if let Some(ch) = u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) {
                    out.push(ch);
                }
            }
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
    out
}

fn android(text: &str) -> Catalog {
    let mut catalog = Catalog::default();
    let mut reader = Reader::from_str(text);
    let mut seen: HashMap<String, usize> = HashMap::new();
    let mut current: Option<(String, String, usize)> = None;
    let mut forms: BTreeMap<String, String> = BTreeMap::new();
    let mut array_index = 0_usize;
    let mut capture: Option<(String, usize, Option<String>)> = None;
    let mut add = |catalog: &mut Catalog, key: String, message: Message, line: usize| {
        if seen.insert(key.clone(), line).is_some() {
            catalog.duplicates.push((key, line));
        } else {
            catalog.push(key, message, line);
        }
    };
    loop {
        let before = position(&reader);
        let event = match reader.read_event() {
            Ok(event) => event,
            Err(error) => {
                catalog
                    .errors
                    .push((line_at(text, position(&reader)), error.to_string()));
                break;
            }
        };
        match event {
            Event::Eof => break,
            Event::Start(start) if capture.is_none() => {
                let local = start.local_name().as_ref().to_owned();
                let translatable = attr(&start, "translatable").is_none_or(|v| v != "false");
                match local.as_str() {
                    "string" if translatable => {
                        let name = attr(&start, "name").unwrap_or_default();
                        capture = Some((name, position(&reader), None));
                        current = Some(("string".to_owned(), String::new(), line_at(text, before)));
                    }
                    "plurals" | "string-array" if translatable => {
                        let name = attr(&start, "name").unwrap_or_default();
                        current = Some((local.clone(), name, line_at(text, before)));
                        forms.clear();
                        array_index = 0;
                    }
                    "item" if current.as_ref().is_some_and(|c| c.0 != "string") => {
                        let quantity = attr(&start, "quantity");
                        capture = Some((String::new(), position(&reader), quantity));
                    }
                    _ => {}
                }
            }
            Event::Empty(start) if capture.is_none() => {
                if start.local_name().as_ref() == "string"
                    && attr(&start, "translatable").is_none_or(|v| v != "false")
                {
                    let name = attr(&start, "name").unwrap_or_default();
                    add(
                        &mut catalog,
                        name,
                        Message::Text(String::new()),
                        line_at(text, before),
                    );
                }
            }
            Event::End(end) => {
                let local = end.local_name().as_ref().to_owned();
                if let Some((name, from, quantity)) = capture.take() {
                    let is_item = local == "item";
                    if local != "string" && !is_item {
                        capture = Some((name, from, quantity));
                        continue;
                    }
                    let value = android_unescape(text.get(from..before).unwrap_or(""));
                    if is_item {
                        match (quantity, current.as_ref()) {
                            (Some(q), _) => {
                                drop(forms.insert(q, value));
                            }
                            (None, Some((_, array, line))) => {
                                add(
                                    &mut catalog,
                                    format!("{array}.{array_index}"),
                                    Message::Text(value),
                                    *line,
                                );
                                array_index += 1;
                            }
                            (None, None) => {}
                        }
                    } else if let Some((_, _, line)) = current.take() {
                        add(&mut catalog, name, Message::Text(value), line);
                    }
                    continue;
                }
                if local == "plurals"
                    && let Some((_, name, line)) = current.take()
                {
                    add(
                        &mut catalog,
                        name,
                        Message::Plural(std::mem::take(&mut forms)),
                        line,
                    );
                } else if local == "string-array" {
                    current = None;
                }
            }
            _ => {}
        }
    }
    catalog
}

fn strings(text: &str) -> Catalog {
    let mut catalog = Catalog::default();
    let mut seen: HashMap<String, usize> = HashMap::new();
    let chars: Vec<char> = text.chars().collect();
    let mut at = 0;
    let mut line = 1;
    let mut tokens: Vec<(String, usize)> = Vec::new();
    while let Some(&c) = chars.get(at) {
        match c {
            '\n' => {
                line += 1;
                at += 1;
            }
            '/' if chars.get(at + 1) == Some(&'*') => {
                at += 2;
                while at < chars.len()
                    && !(chars.get(at) == Some(&'*') && chars.get(at + 1) == Some(&'/'))
                {
                    if chars.get(at) == Some(&'\n') {
                        line += 1;
                    }
                    at += 1;
                }
                at += 2;
            }
            '/' if chars.get(at + 1) == Some(&'/') => {
                while chars.get(at).is_some_and(|c| *c != '\n') {
                    at += 1;
                }
            }
            '"' => {
                let start_line = line;
                at += 1;
                let mut value = String::new();
                while let Some(&c) = chars.get(at) {
                    at += 1;
                    match c {
                        '"' => break,
                        '\\' => {
                            let next = chars.get(at).copied().unwrap_or('\\');
                            at += 1;
                            match next {
                                'n' => value.push('\n'),
                                't' => value.push('\t'),
                                'r' => value.push('\r'),
                                'U' | 'u' => {
                                    let hex: String = chars.iter().skip(at).take(4).collect();
                                    at += 4;
                                    value.extend(
                                        u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32),
                                    );
                                }
                                other => value.push(other),
                            }
                        }
                        '\n' => {
                            line += 1;
                            value.push(c);
                        }
                        _ => value.push(c),
                    }
                }
                tokens.push((value, start_line));
            }
            ';' => {
                match tokens.as_slice() {
                    [(key, key_line), (value, _)] => {
                        if seen.insert(key.clone(), *key_line).is_some() {
                            catalog.duplicates.push((key.clone(), *key_line));
                        } else {
                            catalog.push(key.clone(), Message::Text(value.clone()), *key_line);
                        }
                    }
                    [] => {}
                    _ => catalog
                        .errors
                        .push((line, "expected \"key\" = \"value\";".to_owned())),
                }
                tokens.clear();
                at += 1;
            }
            c if c.is_alphanumeric() || c == '_' => {
                let start_line = line;
                let mut word = String::new();
                while chars
                    .get(at)
                    .is_some_and(|c| c.is_alphanumeric() || matches!(c, '_' | '.' | '-'))
                {
                    word.push(chars.get(at).copied().unwrap_or(' '));
                    at += 1;
                }
                tokens.push((word, start_line));
            }
            _ => at += 1,
        }
    }
    if !tokens.is_empty() {
        catalog
            .errors
            .push((line, "unterminated entry, missing `;`".to_owned()));
    }
    catalog
}

fn xcstrings(text: &str) -> Document {
    let mut doc = Document::default();
    let value: serde_json::Value = match serde_json::from_str(text) {
        Ok(value) => value,
        Err(error) => {
            doc.error = Some((error.line(), error.to_string()));
            return doc;
        }
    };
    let lines = json_lines(text, "\u{1}");
    let source = value
        .get("sourceLanguage")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("en")
        .to_owned();
    doc.source_locale = Some(source.clone());
    let mut catalogs: BTreeMap<String, Catalog> = BTreeMap::new();
    _ = catalogs.entry(source.clone()).or_default();
    let Some(strings) = value.get("strings").and_then(serde_json::Value::as_object) else {
        doc.locales = catalogs;
        return doc;
    };
    for (key, entry) in strings {
        if entry
            .get("shouldTranslate")
            .and_then(serde_json::Value::as_bool)
            == Some(false)
        {
            continue;
        }
        let line = lines
            .get(&format!("strings\u{1}{key}"))
            .and_then(|l| l.first())
            .copied()
            .unwrap_or(1);
        let localizations = entry
            .get("localizations")
            .and_then(serde_json::Value::as_object);
        let mut has_source = false;
        if let Some(localizations) = localizations {
            for (locale, loc) in localizations {
                let unit = |v: &serde_json::Value| {
                    let unit = v.get("stringUnit")?;
                    Some((
                        unit.get("value")?.as_str()?.to_owned(),
                        unit.get("state")
                            .and_then(serde_json::Value::as_str)
                            .unwrap_or("translated")
                            .to_owned(),
                    ))
                };
                let (message, fuzzy) = if let Some((value, state)) = unit(loc) {
                    (Message::Text(value), state != "translated")
                } else if let Some(plural) = loc
                    .pointer("/variations/plural")
                    .and_then(serde_json::Value::as_object)
                {
                    let mut forms = BTreeMap::new();
                    let mut fuzzy = false;
                    for (category, (value, state)) in
                        plural.iter().filter_map(|(c, f)| unit(f).map(|u| (c, u)))
                    {
                        fuzzy |= state != "translated";
                        drop(forms.insert(category.clone(), value));
                    }
                    (Message::Plural(forms), fuzzy)
                } else if let Some(device) = loc
                    .pointer("/variations/device")
                    .and_then(serde_json::Value::as_object)
                {
                    match device.values().find_map(unit) {
                        Some((value, state)) => (Message::Text(value), state != "translated"),
                        None => continue,
                    }
                } else {
                    continue;
                };
                if *locale == source {
                    has_source = true;
                }
                catalogs
                    .entry(locale.clone())
                    .or_default()
                    .entries
                    .push(Entry {
                        key: key.clone(),
                        message,
                        line,
                        reference: None,
                        fuzzy,
                    });
            }
        }
        if !has_source {
            catalogs.entry(source.clone()).or_default().push(
                key.clone(),
                Message::Text(key.clone()),
                line,
            );
        }
    }
    doc.locales = catalogs;
    doc
}

#[cfg(test)]
mod tests {
    use super::{Kind, Message, parse};

    fn one(kind: Kind, text: &str, locale: &str) -> super::Catalog {
        let doc = parse(kind, text, Some(locale), ".");
        assert!(doc.error.is_none(), "{:?}", doc.error);
        doc.locales.into_values().next().unwrap()
    }

    #[test]
    fn json_nested_flat_lines_and_duplicates() {
        let c = one(
            Kind::Json,
            "{\n  \"a\": {\n    \"b\": \"B\",\n    \"b\": \"C\"\n  },\n  \"x.y\": \"Z\"\n}\n",
            "en",
        );
        assert_eq!(c.entries.len(), 2, "{c:?}");
        assert_eq!(c.entries.first().unwrap().key, "a.b", "{c:?}");
        assert_eq!(c.entries.first().unwrap().line, 3, "{c:?}");
        assert_eq!(c.duplicates, vec![("a.b".to_owned(), 4)], "{c:?}");
        assert_eq!(c.entries[1].line, 6, "{c:?}");
    }

    #[test]
    fn yaml_rails_root_is_stripped() {
        let c = one(
            Kind::Yaml,
            "fr:\n  greeting: Bonjour\n  nested:\n    deep: \"Oui\"\n",
            "fr",
        );
        let keys: Vec<_> = c.entries.iter().map(|e| (e.key.as_str(), e.line)).collect();
        assert_eq!(keys, [("greeting", 2), ("nested.deep", 4)], "{c:?}");
    }

    #[test]
    fn multi_locale_json() {
        let doc = parse(
            Kind::Json,
            r#"{"en":{"hi":"Hi"},"fr":{"hi":"Salut"}}"#,
            None,
            ".",
        );
        assert_eq!(doc.locales.len(), 2, "{doc:?}");
        assert_eq!(doc.locales["fr"].entries[0].key, "hi", "{doc:?}");
    }

    #[test]
    fn po_plural_fuzzy_and_header() {
        let text = "msgid \"\"\nmsgstr \"\"\n\"Plural-Forms: nplurals=3; plural=(n%10==1);\\n\"\n\n#, fuzzy\nmsgid \"Hello\"\nmsgstr \"Bonjour\"\n\nmsgctxt \"menu\"\nmsgid \"One file\"\nmsgid_plural \"%d files\"\nmsgstr[0] \"a\"\nmsgstr[1] \"b\"\nmsgstr[2] \"c\"\n";
        let c = one(Kind::Po, text, "ru");
        assert_eq!(c.nplurals, Some(3), "{c:?}");
        assert!(c.entries[0].fuzzy, "{c:?}");
        assert_eq!(c.entries[1].key, "menu::One file", "{c:?}");
        assert!(
            matches!(&c.entries[1].message, Message::Plural(f) if f.len() == 3),
            "{c:?}"
        );
    }

    #[test]
    fn xliff_both_versions() {
        let v12 = r#"<?xml version="1.0"?><xliff version="1.2"><file source-language="en" target-language="de"><body>
<trans-unit id="hi"><source>Hello <x id="INTERPOLATION"/></source><target state="translated">Hallo <x id="INTERPOLATION"/></target></trans-unit>
<trans-unit id="bye"><source>Bye</source></trans-unit></body></file></xliff>"#;
        let doc = parse(Kind::Xliff, v12, None, ".");
        assert_eq!(doc.locales["en"].entries.len(), 2, "{doc:?}");
        assert_eq!(doc.locales["de"].entries.len(), 1, "{doc:?}");
        assert_eq!(
            doc.locales["de"].entries[0].message,
            Message::Text("Hallo <x id=\"INTERPOLATION\"/>".to_owned()),
            "{doc:?}"
        );
        let v2 = r#"<xliff version="2.0" srcLang="en" trgLang="fr"><file id="f"><unit id="a"><segment state="final"><source>A &amp; B</source><target>A et B</target></segment></unit></file></xliff>"#;
        let doc = parse(Kind::Xliff, v2, None, ".");
        assert_eq!(
            doc.locales["en"].entries[0].message,
            Message::Text("A & B".to_owned()),
            "{doc:?}"
        );
        assert_eq!(doc.locales["fr"].entries[0].line, 1, "{doc:?}");
    }

    #[test]
    fn android_strings_plurals_arrays() {
        let text = "<resources>\n<string name=\"a\">Don\\'t <b>go</b></string>\n<string name=\"skip\" translatable=\"false\">x</string>\n<plurals name=\"n\"><item quantity=\"one\">%d song</item><item quantity=\"other\">%d songs</item></plurals>\n<string-array name=\"arr\"><item>One</item><item>Two</item></string-array>\n</resources>";
        let c = one(Kind::Android, text, "en");
        let keys: Vec<_> = c.entries.iter().map(|e| e.key.as_str()).collect();
        assert_eq!(keys, ["a", "n", "arr.0", "arr.1"], "{c:?}");
        assert_eq!(
            c.entries[0].message,
            Message::Text("Don't <b>go</b>".to_owned()),
            "{c:?}"
        );
        assert_eq!(c.entries[0].line, 2, "{c:?}");
    }

    #[test]
    fn ios_strings_and_xcstrings() {
        let c = one(
            Kind::Strings,
            "/* c */\n\"hello\" = \"Hi \\\"%@\\\"\";\n// x\nbye = \"Bye\";\n",
            "en",
        );
        assert_eq!(c.entries.len(), 2, "{c:?}");
        assert_eq!(
            c.entries[0].message,
            Message::Text("Hi \"%@\"".to_owned()),
            "{c:?}"
        );
        assert_eq!(c.entries[1].line, 4, "{c:?}");
        let xc = r#"{"sourceLanguage":"en","strings":{"Hello":{"localizations":{"de":{"stringUnit":{"state":"translated","value":"Hallo"}}}},"%lld items":{"localizations":{"en":{"variations":{"plural":{"one":{"stringUnit":{"state":"translated","value":"%lld item"}},"other":{"stringUnit":{"state":"translated","value":"%lld items"}}}}}}}},"version":"1.0"}"#;
        let doc = parse(Kind::Xcstrings, xc, None, ".");
        assert_eq!(doc.locales["en"].entries.len(), 2, "{doc:?}");
        assert_eq!(doc.locales["de"].entries.len(), 1, "{doc:?}");
    }

    #[test]
    fn arb_skips_metadata() {
        let doc = parse(
            Kind::Arb,
            r#"{"@@locale":"es","hi":"Hola {name}","@hi":{"placeholders":{"name":{}}}}"#,
            Some("x"),
            ".",
        );
        assert_eq!(doc.locales["es"].entries.len(), 1, "{doc:?}");
    }
}
