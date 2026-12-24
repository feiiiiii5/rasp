use std::ops::Range;

use crate::{format::statement_start, options::CssVariant};

const LONGEST_LIST: usize = 2_000;
const MATH_FUNCTIONS: [&str; 22] = [
    "calc",
    "min",
    "max",
    "clamp",
    "round",
    "mod",
    "rem",
    "sin",
    "cos",
    "tan",
    "asin",
    "acos",
    "atan",
    "atan2",
    "pow",
    "sqrt",
    "hypot",
    "log",
    "exp",
    "abs",
    "sign",
    "calc-size",
];

pub fn mask_unread_words(original: &str, variant: CssVariant) -> Option<String> {
    if variant == CssVariant::Css {
        return None;
    }
    let code = CodeText::new(original);
    let source = code.text.as_str();
    let words: Vec<Range<usize>> = match variant {
        CssVariant::Scss => source
            .match_indices(['(', '%', '$'])
            .filter_map(|(at, found)| match found {
                "(" => interpolated_call(source, at),
                "%" => listed_step(&code, at),
                _ => signed_variable(source, at),
            })
            .collect(),
        CssVariant::Less => source
            .match_indices(['[', '%', '~'])
            .filter_map(|(at, found)| match found {
                "[" => numbered_lookup(source, at),
                "%" => interpolated_step(source, at).or_else(|| signed_percentage(source, at)),
                _ => escaped_query(source, at),
            })
            .collect(),
        CssVariant::Css => Vec::new(),
    };
    if words.is_empty() {
        return None;
    }
    let mut masked = original.to_owned();
    for word in words {
        let name = "_".repeat(word.len());
        let is_escaped_string = source[word.start..].starts_with('~');
        masked.replace_range(word.clone(), &name);
        if is_escaped_string {
            masked.replace_range(word.start..=word.start, "@");
        }
    }
    Some(masked)
}

fn interpolated_call(source: &str, open: usize) -> Option<Range<usize>> {
    if !source[..open].ends_with('}') || is_in_directive(&source[..open]) {
        return None;
    }
    let mut depth = 0_usize;
    let mut close = None;
    for (offset, byte) in source[open..].bytes().enumerate().take(LONGEST_LIST) {
        match byte {
            b'(' => depth += 1,
            b')' => {
                depth = depth.saturating_sub(1);
                if depth == 0 && close.is_none() {
                    close = Some(open + offset + 1);
                }
            }
            b'\n' if close.is_none() => return None,
            b';' | b'}' if depth == 0 && !is_in_interpolation(&source[open..open + offset]) => {
                return None;
            }
            b'{' if !source[..open + offset].ends_with('#') => break,
            _ => {}
        }
    }
    close.map(|close| open..close)
}

fn is_in_directive(before: &str) -> bool {
    before[statement_start(before)..]
        .trim_ascii_start()
        .strip_prefix('@')
        .is_some_and(|rule| !["at-root", "nest"].iter().any(|name| rule.starts_with(name)))
}

fn signed_variable(source: &str, dollar: usize) -> Option<Range<usize>> {
    let before = source[..dollar].strip_suffix(['-', '+'])?;
    let follows_name = !before.ends_with(|c: char| c.is_ascii_whitespace() || "(,*/".contains(c));
    if follows_name {
        return None;
    }
    let mut depth = 0_usize;
    for (offset, byte) in before.bytes().rev().enumerate().take(LONGEST_LIST) {
        match byte {
            b')' => depth += 1,
            b'(' if depth > 0 => depth -= 1,
            b'(' => {
                let outer = &before[..before.len() - offset - 1];
                let name = outer
                    .trim_end_matches(|c: char| c.is_ascii_alphanumeric() || "-_.$".contains(c));
                let name = &outer[name.len()..];
                if MATH_FUNCTIONS.iter().any(|math| math.eq_ignore_ascii_case(name)) {
                    return Some(dollar - 1..dollar + 1);
                }
                if !name.is_empty() {
                    return None;
                }
            }
            b';' | b'{' | b'}' => return None,
            _ => {}
        }
    }
    None
}

fn is_in_interpolation(before: &str) -> bool {
    before.rfind("#{").is_some_and(|open| !before[open..].contains('}'))
}

fn listed_step(code: &CodeText, percent: usize) -> Option<Range<usize>> {
    let source = code.text.as_str();
    if source[..percent].ends_with('`') {
        let after = &source[percent + 1..];
        return after
            .starts_with(|c: char| c.is_ascii_whitespace() || ",){;}/!".contains(c))
            .then_some(percent..percent + 1);
    }
    if code.keyframes.iter().any(|block| block.contains(&percent)) {
        return None;
    }
    let number = number_start(source, percent);
    let start = source[..number].trim_ascii_end();
    let start = &start[start.floor_char_boundary(start.len().saturating_sub(LONGEST_LIST))..];
    let list = &start[start.rfind(['{', '}', ';', '/', '(', '"', '\'']).map_or(0, |at| at + 1)..];
    let first = list.trim_ascii_start().split([',', ' ', '\n', '\r', '\t']).next()?;
    (start.ends_with(',')
        && ["from", "to"].iter().any(|step| first.eq_ignore_ascii_case(step))
        && ends_step(source, percent))
    .then_some(number..percent + 1)
}

fn interpolated_step(source: &str, percent: usize) -> Option<Range<usize>> {
    let before = source[..percent].strip_suffix('}')?;
    let name = before.trim_end_matches(|c: char| c.is_ascii_alphanumeric() || "-_".contains(c));
    (name.ends_with("@{") && ends_step(source, percent)).then_some(percent..percent + 1)
}

fn signed_percentage(source: &str, percent: usize) -> Option<Range<usize>> {
    let number = number_start(source, percent);
    let operand = source[..number].strip_suffix(['+', '-'])?;
    let is_glued = operand.ends_with(|c: char| ")]%_\"'".contains(c) || c.is_ascii_alphanumeric());
    let is_exponent = operand
        .strip_suffix(['e', 'E'])
        .is_some_and(|base| base.ends_with(|c: char| c.is_ascii_digit() || c == '.'));
    (number < percent && is_glued && !is_exponent).then_some(percent..percent + 1)
}

fn numbered_lookup(source: &str, open: usize) -> Option<Range<usize>> {
    let key = &source[open + 1..];
    let digits = key.bytes().take_while(u8::is_ascii_digit).count();
    let follows_value = source[..open]
        .ends_with(|c: char| c == ')' || c == '-' || c == '_' || c.is_ascii_alphanumeric());
    (digits > 0 && follows_value && key[digits..].starts_with(']'))
        .then_some(open + 1..open + 1 + digits)
}

fn escaped_query(source: &str, tilde: usize) -> Option<Range<usize>> {
    let before = &source[source.floor_char_boundary(tilde.saturating_sub(LONGEST_LIST))..tilde];
    let line = &before[before.rfind('\n').map_or(0, |at| at + 1)..];
    let string = &source[tilde + 1..];
    let quote = string.chars().next().filter(|quote| matches!(quote, '"' | '\''))?;
    let len =
        string[1..].find([quote, '\n']).filter(|&end| string[1 + end..].starts_with(quote))?;
    let rule = line.rfind("@media ").or_else(|| line.rfind("@container "))?;
    let is_in_block =
        line[rule..].match_indices('{').any(|(at, _)| !line[..rule + at].ends_with('@'));
    (!is_in_block).then_some(tilde..tilde + len + 3)
}

fn number_start(source: &str, end: usize) -> usize {
    source[..end].trim_end_matches(|c: char| c.is_ascii_digit() || c == '.').len()
}

fn ends_step(source: &str, percent: usize) -> bool {
    source[percent + 1..].trim_ascii_start().starts_with([',', '{'])
}

struct CodeText {
    text: String,
    keyframes: Vec<Range<usize>>,
}

enum Scope {
    String(u8),
    Braces { start: usize, is_keyframes: bool },
}

impl CodeText {
    fn new(source: &str) -> Self {
        let bytes = source.as_bytes();
        let mut text = bytes.to_vec();
        let mut keyframes = Vec::new();
        let mut scopes = Vec::new();
        let mut statement = 0;
        let mut at = 0;
        while let Some(&byte) = bytes.get(at) {
            let rest = &bytes[at..];
            if let Some(Scope::String(quote)) = scopes.last() {
                if byte == *quote || byte == b'\n' {
                    scopes.pop();
                } else if rest.starts_with(b"#{") {
                    scopes.push(Scope::Braces { start: at, is_keyframes: false });
                    at += 1;
                } else {
                    let len = if byte == b'\\' { rest.len().min(2) } else { 1 };
                    text[at..at + len].fill(b'_');
                    at += len - 1;
                }
                at += 1;
                continue;
            }
            let mut len = 1;
            match byte {
                b'"' | b'\'' => scopes.push(Scope::String(byte)),
                b'\\' => len = 2,
                b'/' if rest.starts_with(b"/*") => {
                    len = find(&rest[2..], b"*/").map_or(rest.len(), |end| end + 4);
                    text[at..at + len].fill(b' ');
                }
                b'/' if rest.starts_with(b"//") => {
                    len = find(rest, b"\n").unwrap_or(rest.len());
                    text[at..at + len].fill(b' ');
                }
                b'(' if opens_plain_url(bytes, at) => {
                    len = find(rest, b")").unwrap_or(1);
                }
                b'{' => {
                    let is_interpolation =
                        bytes[..at].ends_with(b"#") || bytes[..at].ends_with(b"@");
                    let is_keyframes =
                        !is_interpolation && is_keyframes_rule(&bytes[statement..at]);
                    scopes.push(Scope::Braces { start: at, is_keyframes });
                    if !is_interpolation {
                        statement = at + 1;
                    }
                }
                b'}' => {
                    if let Some(Scope::Braces { start, is_keyframes: true }) = scopes.pop() {
                        keyframes.push(start..at);
                    }
                }
                b';' => statement = at + 1,
                _ => {}
            }
            at += len;
        }
        Self { text: String::from_utf8(text).unwrap_or_default(), keyframes }
    }
}

fn is_keyframes_rule(prelude: &[u8]) -> bool {
    let rule = &prelude[prelude.iter().rposition(|&byte| byte == b'}').map_or(0, |end| end + 1)..];
    let rule = rule.trim_ascii_start();
    let name = rule.split(u8::is_ascii_whitespace).next().unwrap_or_default();
    name.starts_with(b"@") && name.to_ascii_lowercase().ends_with(b"keyframes")
}

fn opens_plain_url(bytes: &[u8], open: usize) -> bool {
    let argument = bytes[open + 1..].trim_ascii_start();
    open.checked_sub(3).is_some_and(|start| bytes[start..open].eq_ignore_ascii_case(b"url"))
        && !argument.starts_with(b"\"")
        && !argument.starts_with(b"'")
}

fn find(bytes: &[u8], needle: &[u8]) -> Option<usize> {
    bytes.windows(needle.len()).position(|window| window == needle)
}
