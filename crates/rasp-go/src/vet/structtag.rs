use std::borrow::Cow;

use crate::ast::{Expr, Field, Ident};
use crate::doc::chars::is_upper;
use crate::literal::unquote;
use crate::source::Pos;
use crate::unicode::is_visible;
use crate::walk::{Visitor, walk_file};

use super::names::Package;
use super::{Parsed, Report};

const NAME: &str = "structtag";
const MAX_EMBEDDING: usize = 100;

#[derive(Clone, Copy)]
struct Var<'p, 's> {
    file: usize,
    ident: &'p Ident<'s>,
    embedded: Option<&'p Expr<'s>>,
    tag: &'p [u8],
}

fn is_exported(name: &str) -> bool {
    name.chars().next().is_some_and(is_upper)
}

fn embedded_name<'p, 's>(typ: &'p Expr<'s>) -> Option<&'p Ident<'s>> {
    match typ {
        Expr::Ident(ident) => Some(ident),
        Expr::Star(star) => embedded_name(&star.x),
        Expr::Selector(selector) => Some(&selector.sel),
        Expr::Index(index) => embedded_name(&index.x),
        Expr::IndexList(index) => embedded_name(&index.x),
        Expr::Paren(paren) => embedded_name(&paren.x),
        _ => None,
    }
}

fn field_tag<'s>(field: &Field<'s>) -> Cow<'s, [u8]> {
    field
        .tag
        .as_ref()
        .and_then(|tag| unquote(tag.value))
        .unwrap_or_default()
}

fn variables<'p, 's>(file: usize, field: &'p Field<'s>, tag: &'p [u8]) -> Vec<Var<'p, 's>> {
    if field.names.is_empty() {
        return embedded_name(&field.typ)
            .map(|ident| Var {
                file,
                ident,
                embedded: Some(&field.typ),
                tag,
            })
            .into_iter()
            .collect();
    }
    field
        .names
        .iter()
        .filter_map(Expr::as_ident)
        .map(|ident| Var {
            file,
            ident,
            embedded: None,
            tag,
        })
        .collect()
}

fn struct_fields<'p, 's>(
    file: usize,
    typ: &'p Expr<'s>,
    package: &Package<'p, 's>,
) -> Option<(usize, &'p [Field<'s>])> {
    let (mut file, mut typ) = (file, typ);
    for _ in 0..MAX_EMBEDDING {
        typ = match typ {
            Expr::Struct(typ) => return Some((file, typ.fields.list)),
            Expr::Index(index) => &index.x,
            Expr::IndexList(index) => &index.x,
            Expr::Paren(paren) => &paren.x,
            Expr::Ident(ident) => {
                let declared = package.declared_type(ident.name)?;
                file = declared.0;
                declared.1
            }
            _ => return None,
        };
    }
    None
}

fn is_key_byte(byte: u8) -> bool {
    byte > b' ' && !matches!(byte, b':' | b'"' | 0x7F)
}

fn skip_spaces(tag: &[u8]) -> &[u8] {
    let spaces = tag.iter().take_while(|byte| **byte == b' ').count();
    &tag[spaces..]
}

fn quoted_length(text: &[u8]) -> Option<usize> {
    let mut index = 1;
    while let Some(byte) = text.get(index) {
        match byte {
            b'"' => return Some(index + 1),
            b'\\' => index += 2,
            _ => index += 1,
        }
    }
    None
}

fn unquote_value(quoted: &[u8]) -> Option<Vec<u8>> {
    unquote(std::str::from_utf8(quoted).ok()?).map(Cow::into_owned)
}

fn lookup(tag: &[u8], wanted: &str) -> Vec<u8> {
    let mut rest = skip_spaces(tag);
    while !rest.is_empty() {
        let key = rest.iter().take_while(|byte| is_key_byte(**byte)).count();
        if key == 0 || rest.get(key) != Some(&b':') || rest.get(key + 1) != Some(&b'"') {
            break;
        }
        let (name, value) = (&rest[..key], &rest[key + 1..]);
        let Some(length) = quoted_length(value) else {
            break;
        };
        if name == wanted.as_bytes() {
            return unquote_value(&value[..length]).unwrap_or_default();
        }
        rest = skip_spaces(&value[length..]);
    }
    Vec::new()
}

fn after_comma(value: &[u8]) -> Option<(usize, &[u8])> {
    let comma = memchr::memchr(b',', value)?;
    Some((comma, &value[comma + 1..]))
}

fn has_suspicious_space(key: &[u8], value: &[u8]) -> bool {
    let is_space = |byte: Option<&u8>| byte == Some(&b' ');
    let options = match key {
        b"xml" => {
            if is_space(value.first())
                || is_space(value.last())
                || memchr::memchr_iter(b' ', value).count() > 1
            {
                return true;
            }
            match after_comma(value) {
                Some((comma, _)) if comma > 0 && value[comma - 1] == b' ' => return true,
                Some((_, options)) => options,
                None => return false,
            }
        }
        b"json" => match after_comma(value) {
            Some((_, options)) => options,
            None => return false,
        },
        b"asn1" => value,
        _ => return false,
    };
    options.contains(&b' ')
}

fn validate(tag: &[u8]) -> Result<(), &'static str> {
    let mut rest = tag;
    while !rest.is_empty() {
        if rest.len() < tag.len() && rest[0] != b' ' {
            return Err("key:\"value\" pairs not separated by spaces");
        }
        rest = skip_spaces(rest);
        if rest.is_empty() {
            break;
        }
        let key = rest.iter().take_while(|byte| is_key_byte(**byte)).count();
        if key == 0 {
            return Err("bad syntax for struct tag key");
        }
        if key + 1 >= rest.len() || rest[key] != b':' {
            return Err("bad syntax for struct tag pair");
        }
        let value = &rest[key + 1..];
        let unquoted = (value[0] == b'"')
            .then(|| quoted_length(value))
            .flatten()
            .filter(|length| *length <= value.len())
            .and_then(|length| Some((length, unquote_value(&value[..length])?)));
        let Some((length, unquoted)) = unquoted else {
            return Err("bad syntax for struct tag value");
        };
        if has_suspicious_space(&rest[..key], &unquoted) {
            return Err("suspicious space in struct tag value");
        }
        rest = &value[length..];
    }
    Ok(())
}

fn go_quote(text: &[u8]) -> String {
    let text = String::from_utf8_lossy(text);
    let plain = |c: char| c == '\t' || c >= ' ' && !matches!(c, '`' | '\u{7F}' | '\u{FEFF}');
    if text.chars().all(plain) {
        return format!("`{text}`");
    }
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' | '\\' => out.extend(['\\', c]),
            '\u{7}' => out.push_str("\\a"),
            '\u{8}' => out.push_str("\\b"),
            '\u{C}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{B}' => out.push_str("\\v"),
            ' ' => out.push(' '),
            _ if is_visible(c) => out.push(c),
            _ if c < '\u{80}' => out.push_str(&format!("\\x{:02x}", u32::from(c))),
            _ if c <= '\u{FFFF}' => out.push_str(&format!("\\u{:04x}", u32::from(c))),
            _ => out.push_str(&format!("\\U{:08x}", u32::from(c))),
        }
    }
    out.push('"');
    out
}

struct Seen {
    key: String,
    value: Vec<u8>,
    level: usize,
    location: String,
}

struct Checker<'r, 'a, 'p, 's> {
    report: &'r mut Report<'a, 's>,
    files: &'p [Parsed<'s>],
    file: usize,
    package: &'r Package<'p, 's>,
}

impl<'s> Checker<'_, '_, '_, 's> {
    fn location(&self, field: Var<'_, 's>) -> String {
        let source = &self.files[field.file];
        format!("{}:{}", source.name, source.lines.line(field.ident.pos))
    }

    fn duplicates(
        &mut self,
        key: &str,
        nearest: Pos,
        field: Var<'_, 's>,
        seen: &mut Vec<Seen>,
        level: usize,
    ) {
        let value = lookup(field.tag, key);
        if value == b"-" || level > MAX_EMBEDDING {
            return;
        }
        if value.is_empty() || value[0] == b',' {
            let Some(typ) = field.embedded else {
                return;
            };
            self.embedded_duplicates(key, nearest, (field.file, typ), seen, level);
            return;
        }
        let name = field.ident.name;
        if key == "xml" && name == "XMLName" {
            return;
        }
        let mut key = key.to_owned();
        let mut parts = value.split(|byte| *byte == b',');
        let first = parts.next().unwrap_or_default().to_vec();
        if key == "xml" && parts.any(|part| part == b"attr") {
            key.push_str(" attribute");
        }
        let known = seen
            .iter()
            .find(|seen| seen.level == level && seen.key == key && seen.value == first);
        if let Some(known) = known {
            let message = format!(
                "struct field {name} repeats {key} tag {} also at {}",
                quote_name(&first),
                known.location
            );
            self.report.add(NAME, nearest, message);
        } else {
            seen.push(Seen {
                key,
                value: first,
                level,
                location: self.location(field),
            });
        }
    }

    fn embedded_duplicates(
        &mut self,
        key: &str,
        nearest: Pos,
        (file, typ): (usize, &Expr<'s>),
        seen: &mut Vec<Seen>,
        level: usize,
    ) {
        let Some((file, fields)) = struct_fields(file, typ, self.package) else {
            return;
        };
        for field in fields {
            let tag = field_tag(field);
            for variable in variables(file, field, &tag) {
                if is_exported(variable.ident.name) {
                    self.duplicates(key, nearest, variable, seen, level + 1);
                }
            }
        }
    }

    fn field(&mut self, variable: Var<'_, 's>, seen: &mut Vec<Seen>) {
        let pos = variable.ident.pos;
        for key in ["json", "xml"] {
            self.duplicates(key, pos, variable, seen, 1);
        }
        if let Err(problem) = validate(variable.tag) {
            let message = format!(
                "struct field tag {} not compatible with reflect.StructTag.Get: {problem}",
                go_quote(variable.tag)
            );
            self.report.add(NAME, pos, message);
        }
        let name = variable.ident.name;
        if variable.embedded.is_some() || is_exported(name) {
            return;
        }
        for encoding in ["json", "xml"] {
            let value = lookup(variable.tag, encoding);
            if !value.is_empty() && value != b"-" {
                let message = format!("struct field {name} has {encoding} tag but is not exported");
                self.report.add(NAME, pos, message);
                return;
            }
        }
    }
}

fn quote_name(name: &[u8]) -> String {
    let quoted = go_quote(name);
    match quoted
        .strip_prefix('`')
        .and_then(|text| text.strip_suffix('`'))
    {
        Some(plain) => format!(
            "\"{}\"",
            plain
                .replace('\\', "\\\\")
                .replace('"', "\\\"")
                .replace('\t', "\\t")
        ),
        None => quoted,
    }
}

impl<'e, 's: 'e> Visitor<'e, 's> for Checker<'_, '_, '_, 's> {
    fn expr(&mut self, expr: &'e Expr<'s>) -> bool {
        if let Expr::Struct(typ) = expr {
            let mut seen = Vec::new();
            for field in typ.fields.list.iter() {
                let tag = field_tag(field);
                for variable in variables(self.file, field, &tag) {
                    self.field(variable, &mut seen);
                }
            }
        }
        true
    }
}

pub(super) fn check<'p, 's>(
    files: &'p [Parsed<'s>],
    file: usize,
    package: &Package<'p, 's>,
    report: &mut Report<'_, 's>,
) {
    let mut checker = Checker {
        report,
        files,
        file,
        package,
    };
    walk_file(&mut checker, &files[file].file);
}
