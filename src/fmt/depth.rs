pub(crate) const MAX_NESTING: usize = 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Syntax {
    Script { jsx: bool },
    Css,
    Yaml,
    Toml,
    Graphql,
    Markdown,
    Markup { expressions: bool },
    Astro,
    Python,
}

pub(crate) fn is_too_deep(text: &str, syntax: Syntax) -> bool {
    text.len() > MAX_NESTING && nesting(text, syntax) > MAX_NESTING
}

fn nesting(text: &str, syntax: Syntax) -> usize {
    let bytes = text.as_bytes();
    match syntax {
        Syntax::Script { jsx } => Script::new(bytes, 0, jsx).run(false).0,
        Syntax::Css => plain(bytes, Comments::Css),
        Syntax::Toml | Syntax::Graphql => plain(bytes, Comments::Hash),
        Syntax::Yaml => yaml(text),
        Syntax::Markdown => markdown(text),
        Syntax::Markup { expressions } => Markup::new(expressions).scan(bytes, 0),
        Syntax::Astro => Markup::new(true).scan(bytes, after_front_matter(bytes)),
        Syntax::Python => python(bytes),
    }
}

fn for_language(info: &str) -> Option<Syntax> {
    let name = info
        .split(|c: char| c.is_whitespace() || c == '{')
        .next()?
        .to_ascii_lowercase();
    Some(match name.as_str() {
        "js" | "javascript" | "node" | "jsx" | "mjs" | "cjs" | "tsx" | "es" | "es6" | "jsm"
        | "wxs" | "typescriptreact" => Syntax::Script { jsx: true },
        "ts" | "typescript" | "mts" | "cts" | "json" | "jsonc" | "json5" | "geojson"
        | "importmap" | "topojson" | "webmanifest" => Syntax::Script { jsx: false },
        "css" | "scss" | "less" => Syntax::Css,
        "yaml" | "yml" => Syntax::Yaml,
        "toml" => Syntax::Toml,
        "graphql" | "gql" => Syntax::Graphql,
        "md" | "markdown" => Syntax::Markdown,
        "py" | "python" | "py3" | "python3" | "pyi" | "pycon" => Syntax::Python,
        "astro" => Syntax::Astro,
        "html" | "htm" | "vue" | "svelte" => Syntax::Markup {
            expressions: !matches!(name.as_str(), "html" | "htm"),
        },
        _ => return None,
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Comments {
    Css,
    Hash,
}

fn skip_quoted(bytes: &[u8], start: usize) -> usize {
    let Some(&quote) = bytes.get(start) else {
        return start;
    };
    let triple = [quote; 3];
    if bytes.get(start..start + 3) == Some(&triple[..]) {
        return find(bytes, start + 3, &triple).map_or(bytes.len(), |at| at + 3);
    }
    let mut index = start + 1;
    while let Some(&byte) = bytes.get(index) {
        match byte {
            b'\\' => index += 2,
            b'\n' => return index,
            _ if byte == quote => return index + 1,
            _ => index += 1,
        }
    }
    index
}

fn find(bytes: &[u8], from: usize, needle: &[u8]) -> Option<usize> {
    let rest = bytes.get(from..)?;
    let at = match needle {
        [byte] => memchr::memchr(*byte, rest),
        _ => memchr::memmem::find(rest, needle),
    };
    at.map(|at| from + at)
}

fn line_end(bytes: &[u8], from: usize) -> usize {
    bytes
        .get(from..)
        .and_then(|rest| memchr::memchr(b'\n', rest))
        .map_or(bytes.len(), |at| from + at)
}

fn plain(bytes: &[u8], comments: Comments) -> usize {
    let mut depth = 0_usize;
    let mut deepest = 0_usize;
    let mut index = 0;
    while let Some(&byte) = bytes.get(index) {
        let next = bytes.get(index + 1).copied();
        let after_space = index == 0 || bytes.get(index - 1).is_some_and(u8::is_ascii_whitespace);
        index = match byte {
            b'"' | b'\'' => skip_quoted(bytes, index),
            b'/' if comments == Comments::Css && next == Some(b'*') => {
                find(bytes, index + 2, b"*/").map_or(bytes.len(), |at| at + 2)
            }
            b'/' if comments == Comments::Css && next == Some(b'/') && after_space => {
                line_end(bytes, index)
            }
            b'#' if comments == Comments::Hash => line_end(bytes, index),
            b'(' | b'[' | b'{' => {
                depth += 1;
                deepest = deepest.max(depth);
                index + 1
            }
            b')' | b']' | b'}' => {
                depth = depth.saturating_sub(1);
                index + 1
            }
            _ => index + 1,
        };
    }
    deepest
}

struct Indents(Vec<usize>);

impl Indents {
    fn level(&mut self, width: usize) -> usize {
        while self.0.last().is_some_and(|&last| last > width) {
            _ = self.0.pop();
        }
        if self.0.last().is_none_or(|&last| last < width) {
            self.0.push(width);
        }
        self.0.len() - 1
    }
}

fn indentation(line: &str) -> (usize, &str) {
    let rest = line.trim_start_matches([' ', '\t']);
    (line.len() - rest.len(), rest)
}

fn block_scalar_header(body: &str) -> bool {
    let value = body
        .find(" #")
        .and_then(|at| body.get(..at))
        .unwrap_or(body)
        .trim_end();
    let token = value.rsplit(' ').next().unwrap_or(value).as_bytes();
    matches!(token.first(), Some(b'|' | b'>'))
        && token.len() <= 3
        && token
            .iter()
            .skip(1)
            .all(|c| matches!(c, b'+' | b'-' | b'1'..=b'9'))
}

fn yaml_quote_end(bytes: &[u8], mut index: usize, quote: u8) -> Option<usize> {
    while let Some(&byte) = bytes.get(index) {
        let escape = if quote == b'"' {
            byte == b'\\'
        } else {
            byte == quote && bytes.get(index + 1) == Some(&quote)
        };
        if escape {
            index += 2;
        } else if byte == quote {
            return Some(index + 1);
        } else {
            index += 1;
        }
    }
    None
}

fn yaml(text: &str) -> usize {
    let mut indents = Indents(vec![0]);
    let mut flow = 0_usize;
    let mut deepest = 0_usize;
    let mut block_scalar: Option<usize> = None;
    let mut open_quote: Option<u8> = None;
    let mut open_plain: Option<usize> = None;
    for line in text.lines() {
        let mut line = line;
        if let Some(quote) = open_quote
            && !line.starts_with("---")
            && !line.starts_with("...")
        {
            let Some(end) = yaml_quote_end(line.as_bytes(), 0, quote) else {
                continue;
            };
            line = line.get(end..).unwrap_or_default();
        }
        open_quote = None;
        let (width, rest) = indentation(line);
        if rest.is_empty() || rest.starts_with('#') {
            continue;
        }
        if let Some(parent) = block_scalar {
            if width > parent {
                continue;
            }
            block_scalar = None;
        }
        let level = indents.level(width);
        let mut markers = 0;
        let mut body = rest;
        while let Some(after) = body
            .strip_prefix("- ")
            .or_else(|| body.strip_prefix("? "))
            .or_else(|| (body == "-").then_some(""))
        {
            markers += 1;
            body = after.trim_start_matches(' ');
        }
        let column = width + rest.len() - body.len();
        let continues_plain = open_plain.is_some_and(|parent| column > parent);
        let mut plain = false;
        let bytes = body.as_bytes();
        let mut index = 0;
        let mut value_start = true;
        let mut line_flow = 0_usize;
        while let Some(&byte) = bytes.get(index) {
            match byte {
                b'#' if index == 0 || bytes.get(index - 1) == Some(&b' ') => break,
                b'"' | b'\'' if value_start || flow > 0 => {
                    let end = yaml_quote_end(bytes, index + 1, byte);
                    if end.is_none() && value_start && !continues_plain {
                        open_quote = Some(byte);
                    }
                    index = end.unwrap_or(bytes.len());
                    value_start = false;
                    continue;
                }
                b'[' | b'{' if value_start || flow > 0 => {
                    flow += 1;
                    line_flow = line_flow.max(flow);
                    value_start = true;
                }
                b']' | b'}' if flow > 0 => {
                    flow -= 1;
                    value_start = false;
                }
                b',' if flow > 0 => value_start = true,
                b':' if bytes.get(index + 1).is_none_or(|next| *next == b' ') => {
                    value_start = true;
                    plain = false;
                }
                b' ' => {}
                b'!' | b'&' if value_start && !continues_plain => {
                    index += bytes
                        .iter()
                        .skip(index)
                        .take_while(|c| !matches!(c, b' ' | b',' | b'[' | b']' | b'{' | b'}'))
                        .count();
                    continue;
                }
                _ => {
                    value_start = false;
                    plain = true;
                }
            }
            index += 1;
        }
        if !continues_plain {
            open_plain = plain.then_some(column);
        }
        if flow == 0 && block_scalar_header(body) {
            block_scalar = Some(width);
        }
        deepest = deepest.max(level + markers + line_flow.max(flow));
    }
    deepest
}

const fn is_word_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte >= 0x80
}

const PYTHON_OPERATOR_WORDS: &[&[u8]] = &[
    b"and", b"or", b"in", b"is", b"if", b"else", b"elif", b"return", b"yield", b"await", b"assert",
    b"del", b"for", b"while", b"with", b"as", b"from", b"import", b"raise", b"except", b"case",
    b"match",
];

fn python(bytes: &[u8]) -> usize {
    let mut indents = Indents(vec![0]);
    let mut level = 0;
    let mut brackets = 0_usize;
    let mut prefix = 0_usize;
    let mut postfix = 0_usize;
    let mut operand = false;
    let mut lambda_header = false;
    let mut deepest = 0_usize;
    let mut index = 0;
    let mut line_start = true;
    while let Some(&byte) = bytes.get(index) {
        if std::mem::take(&mut line_start) && brackets == 0 {
            let width = bytes
                .iter()
                .skip(index)
                .take_while(|c| matches!(c, b' ' | b'\t'))
                .count();
            if !matches!(bytes.get(index + width), None | Some(b'\n' | b'\r' | b'#')) {
                level = indents.level(width);
                prefix = 0;
                postfix = 0;
                operand = false;
            }
        }
        let before = index.checked_sub(1).and_then(|at| bytes.get(at)).copied();
        let next = bytes.get(index + 1).copied();
        index = match byte {
            b'\n' => {
                line_start = true;
                index + 1
            }
            b' ' | b'\t' | b'\r' => index + 1,
            b'\\' => index + 2,
            b'#' => line_end(bytes, index),
            b'"' | b'\'' => {
                prefix = 0;
                operand = true;
                skip_quoted(bytes, index)
            }
            b'(' | b'[' | b'{' => {
                if matches!(before, Some(b')' | b']')) {
                    postfix += 1;
                }
                brackets += 1;
                operand = false;
                index + 1
            }
            b')' | b']' | b'}' => {
                brackets = brackets.saturating_sub(1);
                operand = true;
                index + 1
            }
            b',' | b';' => {
                prefix = 0;
                postfix = 0;
                operand = false;
                index + 1
            }
            b'.' if next.is_some_and(|c| c.is_ascii_alphabetic() || c == b'_')
                && !before.is_some_and(|c| c.is_ascii_digit()) =>
            {
                postfix += 1;
                index + 1
            }
            b'-' | b'+' | b'~' if !operand => {
                prefix += 1;
                index + 1
            }
            b':' if lambda_header => {
                lambda_header = false;
                index + 1
            }
            _ if is_word_byte(byte) => {
                let length = bytes
                    .iter()
                    .skip(index)
                    .take_while(|c| is_word_byte(**c))
                    .count();
                let word = bytes.get(index..index + length).unwrap_or_default();
                if word == b"lambda" {
                    prefix += 1;
                    lambda_header = true;
                    operand = false;
                } else if word == b"not" {
                    prefix += 1;
                    postfix = 0;
                    operand = false;
                } else if PYTHON_OPERATOR_WORDS.contains(&word) {
                    postfix = 0;
                    operand = false;
                } else if !lambda_header {
                    prefix = 0;
                    operand = true;
                }
                index + length
            }
            _ => {
                postfix = 0;
                operand = false;
                index + 1
            }
        };
        deepest = deepest.max(level + brackets + prefix + postfix);
    }
    deepest
}

fn markdown_markers(mut rest: &str) -> (usize, &str) {
    let mut markers = 0;
    loop {
        let trimmed = rest.trim_start_matches([' ', '\t']);
        if let Some(after) = trimmed.strip_prefix('>') {
            markers += 1;
            rest = after;
            continue;
        }
        let bullet = ["- ", "* ", "+ "]
            .iter()
            .find_map(|bullet| trimmed.strip_prefix(bullet));
        let ordered = || {
            let digits = trimmed.bytes().take_while(u8::is_ascii_digit).count();
            let after = trimmed.get(digits..)?;
            (digits > 0 && digits < 10)
                .then(|| {
                    after
                        .strip_prefix(". ")
                        .or_else(|| after.strip_prefix(") "))
                })
                .flatten()
        };
        match bullet.or_else(ordered) {
            Some(after) => {
                markers += 1;
                rest = after;
            }
            None => return (markers, trimmed),
        }
    }
}

#[derive(Default)]
struct Emphasis {
    offset: usize,
    stars: Vec<usize>,
    underscores: Vec<usize>,
    pairs: Vec<(usize, usize)>,
}

impl Emphasis {
    fn scan(&mut self, line: &[u8]) {
        let mut index = 0;
        while let Some(&byte) = line.get(index) {
            if !matches!(byte, b'*' | b'_') {
                index += 1;
                continue;
            }
            let run = line.iter().skip(index).take_while(|c| **c == byte).count();
            let before = index.checked_sub(1).and_then(|at| line.get(at)).copied();
            let after = line.get(index + run).copied();
            let space = |c: Option<u8>| c.is_none_or(|c| c.is_ascii_whitespace());
            let punct = |c: Option<u8>| c.is_some_and(|c| c.is_ascii_punctuation());
            let left = !space(after) && (!punct(after) || space(before) || punct(before));
            let right = !space(before) && (!punct(before) || space(after) || punct(after));
            let (opens, closes) = if byte == b'_' {
                (
                    left && (!right || punct(before)),
                    right && (!left || punct(after)),
                )
            } else {
                (left, right)
            };
            let stack = if byte == b'_' {
                &mut self.underscores
            } else {
                &mut self.stars
            };
            let position = self.offset + index;
            match stack.pop() {
                Some(start) if closes => self.pairs.push((start, position)),
                popped => {
                    stack.extend(popped);
                    if opens {
                        stack.push(position);
                    }
                }
            }
            index += run;
        }
        self.offset += line.len() + 1;
    }

    fn finish(&mut self) -> usize {
        let mut pairs = std::mem::take(&mut self.pairs);
        *self = Self::default();
        pairs.sort_unstable();
        let mut ends: Vec<usize> = Vec::new();
        let mut deepest = 0;
        for (start, end) in pairs {
            while ends.last().is_some_and(|&last| last < start) {
                ends.truncate(ends.len() - 1);
            }
            ends.push(end);
            deepest = deepest.max(ends.len());
        }
        deepest
    }
}

fn markdown(text: &str) -> usize {
    let mut indents = Indents(vec![0]);
    let mut tags = Markup::new(false);
    let mut html_block = false;
    let mut emphasis = Emphasis::default();
    let mut paragraph = 0_usize;
    let mut deepest = 0_usize;
    let mut fence: Option<(String, Option<Syntax>, usize, String)> = None;
    for line in text.lines() {
        let (width, rest) = indentation(line);
        let (markers, body) = markdown_markers(rest);
        if let Some((marker, syntax, container, mut code)) = fence.take() {
            if body.starts_with(&marker) && body.trim_end().trim_start_matches(&*marker).is_empty()
            {
                if let Some(syntax) = syntax {
                    deepest = deepest.max(container + nesting(&code, syntax));
                }
            } else {
                code.push_str(line);
                code.push('\n');
                fence = Some((marker, syntax, container, code));
            }
            continue;
        }
        if body.is_empty() {
            tags.open.clear();
            html_block = false;
            deepest = deepest.max(paragraph + emphasis.finish());
            paragraph = 0;
            continue;
        }
        let container = indents.level(width) + markers;
        let fence_char = body.as_bytes().first().copied();
        if matches!(fence_char, Some(b'`' | b'~')) {
            let run = body
                .bytes()
                .take_while(|byte| Some(*byte) == fence_char)
                .count();
            if run >= 3 {
                let (marker, info) = body.split_at(run);
                fence = Some((
                    marker.to_owned(),
                    for_language(info.trim()),
                    container,
                    String::new(),
                ));
                deepest = deepest.max(container).max(paragraph + emphasis.finish());
                paragraph = 0;
                continue;
            }
        }
        let html = without_code_spans(body);
        let bytes = html.as_bytes();
        html_block = html_block
            || bytes.first() == Some(&b'<')
                && bytes
                    .get(1)
                    .is_some_and(|c| c.is_ascii_alphabetic() || matches!(c, b'/' | b'!' | b'?'));
        let tag_depth = if html_block {
            tags.scan(bytes, 0).max(tags.open.len())
        } else {
            Markup::new(false).scan(bytes, 0)
        };
        emphasis.scan(bytes);
        paragraph = paragraph.max(container);
        deepest = deepest.max(container + tag_depth);
    }
    deepest = deepest.max(paragraph + emphasis.finish());
    if let Some((_, Some(syntax), container, code)) = fence {
        deepest = deepest.max(container + nesting(&code, syntax));
    }
    deepest
}

fn without_code_spans(line: &str) -> String {
    let bytes = line.as_bytes();
    let mut kept = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while let Some(&byte) = bytes.get(index) {
        if byte == b'`' {
            let run = bytes
                .iter()
                .skip(index)
                .take_while(|next| **next == b'`')
                .count();
            let ticks = vec![b'`'; run];
            let mut search = index + run;
            let close = loop {
                match find(bytes, search, &ticks) {
                    Some(at) if bytes.get(at + run) == Some(&b'`') => {
                        search = at
                            + bytes
                                .iter()
                                .skip(at)
                                .take_while(|next| **next == b'`')
                                .count();
                    }
                    other => break other,
                }
            };
            if let Some(at) = close {
                index = at + run;
                continue;
            }
            kept.extend(std::iter::repeat_n(b'`', run));
            index += run;
            continue;
        }
        kept.push(byte);
        index += 1;
    }
    String::from_utf8_lossy(&kept).into_owned()
}

const VOID_ELEMENTS: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source",
    "track", "wbr",
];

const CLOSES_P: &[&str] = &[
    "address",
    "article",
    "aside",
    "blockquote",
    "div",
    "dl",
    "fieldset",
    "footer",
    "form",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "header",
    "hr",
    "main",
    "nav",
    "ol",
    "p",
    "pre",
    "section",
    "table",
    "ul",
];

fn implied_closes(opening: &str) -> &'static [&'static str] {
    match opening {
        "li" => &["li"],
        "dt" | "dd" => &["dt", "dd"],
        "td" | "th" => &["td", "th"],
        "tr" => &["tr", "td", "th"],
        "thead" | "tbody" | "tfoot" => &["thead", "tbody", "tfoot", "tr", "td", "th"],
        "option" => &["option"],
        "optgroup" => &["optgroup", "option"],
        "rt" | "rp" => &["rt", "rp"],
        _ if CLOSES_P.contains(&opening) => &["p"],
        _ => &[],
    }
}

const fn is_name_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b':' | b'.' | b'_')
}

struct Markup {
    expressions: bool,
    open: Vec<String>,
}

impl Markup {
    const fn new(expressions: bool) -> Self {
        Self {
            expressions,
            open: Vec::new(),
        }
    }

    fn scan(&mut self, bytes: &[u8], mut index: usize) -> usize {
        let mut deepest = self.open.len();
        while let Some(&byte) = bytes.get(index) {
            let next = bytes.get(index + 1).copied();
            index = match byte {
                b'<' if bytes.get(index + 1..index + 4) == Some(b"!--") => {
                    find(bytes, index + 4, b"-->").map_or(bytes.len(), |at| at + 3)
                }
                b'<' if next == Some(b'/') => self.close_tag(bytes, index + 2),
                b'<' if next.is_some_and(|c| c.is_ascii_alphabetic()) => {
                    let (end, inner) = self.open_tag(bytes, index + 1);
                    deepest = deepest.max(inner);
                    end
                }
                b'{' if self.expressions && ends_svelte_block(bytes, index) => {
                    if let Some(at) = self.open.iter().rposition(|name| name == "{#") {
                        self.open.truncate(at);
                    }
                    find(bytes, index, b"}").map_or(bytes.len(), |at| at + 1)
                }
                b'{' if self.expressions => {
                    let block = next;
                    let (inner, end) = Script::new(bytes, index, true).run(true);
                    deepest = deepest.max(self.open.len() + inner);
                    if block == Some(b'#') {
                        self.open.push("{#".to_owned());
                    }
                    end
                }
                b'<' => index + 1,
                _ => {
                    let rest = bytes.get(index..).unwrap_or_default();
                    let at = if self.expressions {
                        memchr::memchr2(b'<', b'{', rest)
                    } else {
                        memchr::memchr(b'<', rest)
                    };
                    at.map_or(bytes.len(), |at| index + at)
                }
            };
            deepest = deepest.max(self.open.len());
            if deepest > MAX_NESTING {
                return deepest;
            }
        }
        deepest
    }

    fn close_tag(&mut self, bytes: &[u8], start: usize) -> usize {
        let length = bytes
            .iter()
            .skip(start)
            .take_while(|byte| is_name_byte(**byte))
            .count();
        let name = String::from_utf8_lossy(bytes.get(start..start + length).unwrap_or_default())
            .to_ascii_lowercase();
        if let Some(at) = self.open.iter().rposition(|open| *open == name) {
            self.open.truncate(at);
        }
        find(bytes, start, b">").map_or(bytes.len(), |at| at + 1)
    }

    fn open_tag(&mut self, bytes: &[u8], start: usize) -> (usize, usize) {
        let length = bytes
            .iter()
            .skip(start)
            .take_while(|byte| is_name_byte(**byte))
            .count();
        let raw = bytes.get(start..start + length).unwrap_or_default();
        let name = String::from_utf8_lossy(raw).to_ascii_lowercase();
        let after = bytes.get(start + length).copied();
        if name.ends_with(':')
            || !after.is_some_and(|c| c.is_ascii_whitespace() || c == b'>' || c == b'/')
        {
            return (start, self.open.len());
        }
        let mut index = start + length;
        let mut deepest = self.open.len();
        let self_closing = loop {
            let Some(&byte) = bytes.get(index) else {
                return (start, self.open.len());
            };
            match byte {
                b'<' => return (start, self.open.len()),
                b'>' => {
                    let closing = bytes.get(index - 1) == Some(&b'/');
                    index += 1;
                    break closing;
                }
                b'"' | b'\'' => {
                    let end = find(bytes, index + 1, &[byte]).unwrap_or(bytes.len());
                    let value = bytes.get(index + 1..end).unwrap_or_default();
                    let script = self.expressions
                        && bytes
                            .get(..index)
                            .and_then(|before| {
                                let name_end = before.iter().rposition(|c| *c == b'=')?;
                                let name_start = before
                                    .get(..name_end)?
                                    .iter()
                                    .rposition(u8::is_ascii_whitespace)
                                    .map_or(0, |at| at + 1);
                                before.get(name_start..name_end)
                            })
                            .is_some_and(|attr| {
                                attr.first()
                                    .is_some_and(|c| matches!(c, b':' | b'@' | b'#'))
                                    || attr.starts_with(b"v-")
                            });
                    if script {
                        deepest = deepest
                            .max(self.open.len() + 1 + Script::new(value, 0, true).run(false).0);
                    }
                    index = end + 1;
                }
                b'{' if self.expressions => {
                    let (inner, end) = Script::new(bytes, index, true).run(true);
                    deepest = deepest.max(self.open.len() + 1 + inner);
                    index = end;
                }
                _ => index += 1,
            }
        };
        let implied = implied_closes(&name);
        while self
            .open
            .last()
            .is_some_and(|last| implied.contains(&last.as_str()))
        {
            self.open.truncate(self.open.len() - 1);
        }
        if self_closing || VOID_ELEMENTS.contains(&name.as_str()) {
            return (index, deepest.max(self.open.len() + 1));
        }
        let is_text = !self.expressions && matches!(name.as_str(), "textarea" | "title");
        if is_text || matches!(name.as_str(), "script" | "style") {
            let close = format!("</{name}");
            let end = find_closing_tag(bytes, index, close.as_bytes()).unwrap_or(bytes.len());
            let body = bytes.get(index..end).unwrap_or_default();
            let syntax = if name == "style" {
                Some(Syntax::Css)
            } else if name == "script" {
                Some(Syntax::Script { jsx: true })
            } else {
                None
            };
            let inner = syntax.map_or(0, |syntax| nesting(&String::from_utf8_lossy(body), syntax));
            let end = find(bytes, end, b">").map_or(bytes.len(), |at| at + 1);
            return (end, deepest.max(self.open.len() + 1 + inner));
        }
        self.open.push(name);
        (index, deepest.max(self.open.len()))
    }
}

fn ends_svelte_block(bytes: &[u8], index: usize) -> bool {
    let rest = bytes.get(index..).unwrap_or_default();
    [&b"{/if"[..], b"{/each", b"{/await", b"{/key", b"{/snippet"]
        .iter()
        .filter_map(|start| rest.strip_prefix(*start))
        .any(|rest| rest.trim_ascii_start().starts_with(b"}"))
}

fn after_front_matter(bytes: &[u8]) -> usize {
    let start = bytes.len() - bytes.trim_ascii_start().len();
    if bytes.get(start..start + 3) != Some(b"---") {
        return 0;
    }
    find(bytes, start + 3, b"---").map_or(0, |at| at + 3)
}

fn find_closing_tag(bytes: &[u8], from: usize, needle: &[u8]) -> Option<usize> {
    let first = *needle.first()?;
    memchr::memchr_iter(first, bytes.get(from..)?)
        .map(|at| from + at)
        .find(|&at| {
            bytes
                .get(at..at + needle.len())
                .is_some_and(|window| window.eq_ignore_ascii_case(needle))
        })
}

const STATEMENT: usize = 0;
const UNARY: usize = 1;
const MEMBER: usize = 2;
const TERNARY: usize = 3;
const ARROW: usize = 4;
const ASSIGN: usize = 5;
const ANGLE: usize = 6;
const LABEL: usize = 7;
const CHAINS: usize = 8;

enum Frame {
    Code {
        close: u8,
        head: bool,
        chains: [usize; CHAINS],
        saved_statement: usize,
        assigned: bool,
    },
    Template,
    JsxTag,
    JsxChildren,
}

#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag is independent lexer state"
)]
struct Script<'b> {
    bytes: &'b [u8],
    index: usize,
    jsx: bool,
    frames: Vec<Frame>,
    total: usize,
    deepest: usize,
    expect_operand: bool,
    ended_operand: bool,
    newline: bool,
    pending_head: bool,
}

const fn is_unary_keyword(word: &[u8]) -> bool {
    matches!(
        word,
        b"typeof" | b"void" | b"delete" | b"await" | b"new" | b"yield"
    )
}

const fn is_operator_keyword(word: &[u8]) -> bool {
    matches!(
        word,
        b"return"
            | b"throw"
            | b"case"
            | b"in"
            | b"of"
            | b"instanceof"
            | b"else"
            | b"extends"
            | b"export"
            | b"default"
            | b"do"
            | b"satisfies"
            | b"as"
    )
}

const fn is_head_keyword(word: &[u8]) -> bool {
    matches!(word, b"for" | b"while" | b"if" | b"with")
}

impl<'b> Script<'b> {
    fn new(bytes: &'b [u8], index: usize, jsx: bool) -> Self {
        Self {
            bytes,
            index,
            jsx,
            frames: vec![Self::code(0, false)],
            total: 0,
            deepest: 0,
            expect_operand: true,
            ended_operand: false,
            newline: false,
            pending_head: false,
        }
    }

    const fn code(close: u8, head: bool) -> Frame {
        Frame::Code {
            close,
            head,
            chains: [0; CHAINS],
            saved_statement: 0,
            assigned: false,
        }
    }

    fn peek(&self, offset: usize) -> Option<u8> {
        self.bytes.get(self.index + offset).copied()
    }

    fn bump(&mut self, chain: usize) {
        if let Some(Frame::Code { chains, .. }) = self.frames.last_mut()
            && let Some(count) = chains.get_mut(chain)
        {
            *count += 1;
            self.total += 1;
        }
    }

    fn clear(&mut self, which: &[usize]) {
        let has_chains = self.total >= self.frames.len();
        if let Some(Frame::Code {
            chains,
            saved_statement,
            assigned,
            ..
        }) = self.frames.last_mut()
        {
            if which.contains(&ASSIGN) {
                *assigned = false;
            }
            if !has_chains {
                return;
            }
            for &chain in which {
                if let Some(count) = chains.get_mut(chain) {
                    if chain == STATEMENT && *count > 0 {
                        *saved_statement = *count;
                    }
                    self.total -= *count;
                    *count = 0;
                }
            }
        }
    }

    fn assigned_before(&mut self) -> bool {
        match self.frames.last_mut() {
            Some(Frame::Code { assigned, .. }) => std::mem::replace(assigned, true),
            _ => false,
        }
    }

    fn end_statement(&mut self) {
        self.clear(&[
            STATEMENT, UNARY, MEMBER, TERNARY, ARROW, ASSIGN, ANGLE, LABEL,
        ]);
    }

    fn end_operand_chain(&mut self) {
        self.clear(&[UNARY, MEMBER, ANGLE]);
    }

    fn chain(&self, which: usize) -> usize {
        match self.frames.last() {
            Some(Frame::Code { chains, .. }) => chains.get(which).copied().unwrap_or(0),
            _ => 0,
        }
    }

    fn push(&mut self, frame: Frame) {
        self.frames.push(frame);
        self.total += 1;
    }

    fn pop(&mut self) -> Option<Frame> {
        if self.frames.len() < 2 {
            return None;
        }
        let frame = self.frames.pop()?;
        let chains = match &frame {
            Frame::Code { chains, .. } => chains.iter().sum(),
            _ => 0,
        };
        self.total -= 1 + chains;
        Some(frame)
    }

    const fn operand(&mut self) {
        self.expect_operand = false;
        self.ended_operand = true;
    }

    const fn operator(&mut self) {
        self.expect_operand = true;
        self.ended_operand = false;
    }

    fn run(mut self, stop_at_root: bool) -> (usize, usize) {
        let mut started = false;
        while self.index < self.bytes.len() {
            if stop_at_root && started && self.frames.len() == 1 {
                break;
            }
            match self.frames.last() {
                Some(Frame::Template) => self.template(),
                Some(Frame::JsxTag) => self.jsx_tag(),
                Some(Frame::JsxChildren) => self.jsx_children(),
                _ => self.code_token(),
            }
            started = true;
            self.deepest = self.deepest.max(self.total);
            if self.deepest > MAX_NESTING {
                break;
            }
        }
        (self.deepest, self.index)
    }

    fn skip_to(&mut self, find: impl Fn(&[u8]) -> Option<usize>) {
        self.index = self
            .bytes
            .get(self.index..)
            .and_then(find)
            .map_or(self.bytes.len(), |at| self.index + at);
    }

    fn template(&mut self) {
        match self.peek(0) {
            Some(b'\\') => self.index += 2,
            Some(b'`') => {
                self.index += 1;
                _ = self.pop();
                self.operand();
            }
            Some(b'$') if self.peek(1) == Some(b'{') => {
                self.index += 2;
                self.push(Self::code(b'}', false));
                self.operator();
            }
            Some(b'$') => self.index += 1,
            _ => self.skip_to(|rest| memchr::memchr3(b'\\', b'`', b'$', rest)),
        }
    }

    fn jsx_tag(&mut self) {
        match self.peek(0) {
            Some(b'/') if self.peek(1) == Some(b'>') => {
                self.index += 2;
                _ = self.pop();
                self.after_jsx_element();
            }
            Some(b'>') => {
                self.index += 1;
                if let Some(last) = self.frames.last_mut() {
                    *last = Frame::JsxChildren;
                }
            }
            Some(b'"' | b'\'') => self.index = skip_quoted(self.bytes, self.index),
            Some(b'{') => {
                self.index += 1;
                self.push(Self::code(b'}', false));
                self.operator();
            }
            Some(b'/') => self.index += 1,
            _ => self.skip_to(|rest| {
                rest.iter()
                    .position(|c| matches!(c, b'/' | b'>' | b'"' | b'\'' | b'{'))
            }),
        }
    }

    fn jsx_children(&mut self) {
        match self.peek(0) {
            Some(b'<') if self.peek(1) == Some(b'/') => {
                self.index =
                    find(self.bytes, self.index, b">").map_or(self.bytes.len(), |at| at + 1);
                _ = self.pop();
                self.after_jsx_element();
            }
            Some(b'<')
                if self
                    .peek(1)
                    .is_some_and(|c| c.is_ascii_alphabetic() || c == b'>') =>
            {
                self.index += 1;
                self.push(Frame::JsxTag);
            }
            Some(b'{') => {
                self.index += 1;
                self.push(Self::code(b'}', false));
                self.operator();
            }
            Some(b'<') => self.index += 1,
            _ => self.skip_to(|rest| memchr::memchr2(b'<', b'{', rest)),
        }
    }

    fn after_jsx_element(&mut self) {
        if matches!(self.frames.last(), Some(Frame::Code { .. })) {
            self.operand();
        }
    }

    fn word(&mut self) {
        let start = self.index;
        let number = self.bytes.get(start).is_some_and(u8::is_ascii_digit)
            || self.bytes.get(start) == Some(&b'.');
        let length = self
            .bytes
            .iter()
            .skip(start)
            .take_while(|c| {
                c.is_ascii_alphanumeric()
                    || matches!(c, b'_' | b'$' | b'#')
                    || **c >= 0x80
                    || number && **c == b'.'
            })
            .count();
        self.index += length.max(1);
        let word = self.bytes.get(start..start + length).unwrap_or_default();
        let member = self.index_before(start) == Some(b'.');
        if self.newline && self.ended_operand && !member {
            self.end_statement();
        }
        if member {
            self.operand();
            return;
        }
        if word == b"else" {
            if let Some(Frame::Code {
                chains,
                saved_statement,
                ..
            }) = self.frames.last_mut()
                && let Some(statement) = chains.get_mut(STATEMENT)
            {
                self.total = self.total - *statement + *saved_statement;
                *statement = *saved_statement;
            }
            self.operator();
        } else if word == b"do" {
            self.bump(STATEMENT);
            self.operator();
        } else if is_head_keyword(word) {
            self.pending_head = true;
            self.operator();
        } else if self.expect_operand && is_unary_keyword(word) {
            self.bump(UNARY);
            self.operator();
        } else if is_operator_keyword(word) {
            if word == b"case" || word == b"default" {
                self.clear(&[LABEL]);
            }
            self.end_operand_chain();
            self.operator();
        } else {
            self.operand();
        }
    }

    fn index_before(&self, start: usize) -> Option<u8> {
        self.bytes
            .get(..start)?
            .iter()
            .rev()
            .find(|c| !c.is_ascii_whitespace())
            .copied()
    }

    fn skip_regex(&mut self) {
        let mut index = self.index + 1;
        let mut class = false;
        while let Some(&byte) = self.bytes.get(index) {
            match byte {
                b'\\' => index += 1,
                b'[' => class = true,
                b']' => class = false,
                b'/' if !class => break,
                b'\n' => break,
                _ => {}
            }
            index += 1;
        }
        self.index = index + 1;
        while self.peek(0).is_some_and(|c| c.is_ascii_alphabetic()) {
            self.index += 1;
        }
        self.operand();
    }

    fn close(&mut self, byte: u8) {
        self.index += 1;
        let matches =
            matches!(self.frames.last(), Some(Frame::Code { close, .. }) if *close == byte);
        if !matches {
            return;
        }
        let Some(Frame::Code { head, .. }) = self.pop() else {
            return;
        };
        if matches!(
            self.frames.last(),
            Some(Frame::Template | Frame::JsxTag | Frame::JsxChildren)
        ) {
            return;
        }
        if head {
            self.bump(STATEMENT);
            self.operator();
        } else if byte == b'}' {
            self.end_statement();
            self.expect_operand = true;
            self.ended_operand = true;
        } else {
            self.operand();
        }
    }

    fn open(&mut self, byte: u8) {
        self.index += 1;
        let close = match byte {
            b'(' => b')',
            b'[' => b']',
            _ => b'}',
        };
        let head = byte == b'(' && std::mem::take(&mut self.pending_head);
        if byte != b'{' && !head && !self.expect_operand {
            self.bump(MEMBER);
        }
        self.push(Self::code(close, head));
        self.operator();
    }

    fn code_token(&mut self) {
        let Some(byte) = self.peek(0) else {
            return;
        };
        let next = self.peek(1);
        if byte.is_ascii_whitespace() {
            let rest = self.bytes.get(self.index..).unwrap_or_default();
            let blank = rest
                .iter()
                .take_while(|c| c.is_ascii_whitespace())
                .inspect(|c| self.newline |= **c == b'\n')
                .count();
            self.index += blank;
            return;
        }
        let newline = std::mem::take(&mut self.newline);
        match byte {
            b'/' if next == Some(b'/') => {
                self.index = line_end(self.bytes, self.index);
                self.newline = newline;
            }
            b'/' if next == Some(b'*') => {
                self.index =
                    find(self.bytes, self.index + 2, b"*/").map_or(self.bytes.len(), |at| at + 2);
                self.newline = newline;
            }
            b'/' if self.expect_operand => self.skip_regex(),
            b'"' | b'\'' => {
                if newline && self.ended_operand {
                    self.end_statement();
                }
                self.index = skip_quoted(self.bytes, self.index);
                self.operand();
            }
            b'`' => {
                self.index += 1;
                self.push(Frame::Template);
            }
            b'(' | b'[' | b'{' => {
                if newline && self.ended_operand && byte == b'{' {
                    self.end_statement();
                }
                self.open(byte);
            }
            b')' | b']' | b'}' => self.close(byte),
            b';' => {
                self.index += 1;
                self.end_statement();
                self.operator();
            }
            b',' => {
                self.index += 1;
                self.clear(&[UNARY, MEMBER, TERNARY, ARROW, ASSIGN, ANGLE, LABEL]);
                self.operator();
            }
            b'?' => self.question(next),
            b'=' if next == Some(b'>') => {
                self.index += 2;
                self.clear(&[UNARY, MEMBER]);
                self.bump(ARROW);
                self.operator();
            }
            b'=' if next == Some(b'=') => {
                self.index += 2;
                self.end_operand_chain();
                self.operator();
            }
            b'=' => {
                self.index += 1;
                self.clear(&[UNARY, MEMBER, ANGLE]);
                if self.assigned_before() {
                    self.bump(ASSIGN);
                }
                self.operator();
            }
            b'.' if next == Some(b'.') => {
                self.index += 3;
                self.operator();
            }
            b'.' if next.is_some_and(|c| c.is_ascii_digit()) && self.expect_operand => self.word(),
            b'.' => {
                self.index += 1;
                self.bump(MEMBER);
                self.expect_operand = true;
                self.ended_operand = false;
            }
            b'<' => self.angle(newline),
            b'>' => self.close_angle(),
            b'+' | b'-' if next == Some(byte) => {
                self.index += 2;
                if self.expect_operand {
                    self.bump(UNARY);
                } else {
                    self.operand();
                }
            }
            b'!' | b'~' | b'+' | b'-' if self.expect_operand => {
                self.index += 1;
                self.bump(UNARY);
            }
            b':' => self.colon(),
            _ if byte.is_ascii_alphanumeric()
                || matches!(byte, b'_' | b'$' | b'#' | b'@')
                || byte >= 0x80 =>
            {
                self.newline = newline;
                self.word();
            }
            _ => {
                self.index += 1;
                self.end_operand_chain();
                self.operator();
            }
        }
    }

    fn colon(&mut self) {
        let label = self.chain(TERNARY) == 0
            && self.ended_operand
            && self
                .index_before(self.index)
                .is_some_and(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'$'));
        self.index += 1;
        self.clear(&[UNARY, MEMBER, ANGLE]);
        if label {
            self.bump(LABEL);
        }
        self.operator();
    }

    fn question(&mut self, next: Option<u8>) {
        if next == Some(b'.') && !self.peek(2).is_some_and(|c| c.is_ascii_digit()) {
            self.index += 2;
            self.bump(MEMBER);
            self.expect_operand = true;
            self.ended_operand = false;
        } else if next == Some(b'?') {
            self.index += 2;
            self.end_operand_chain();
            self.operator();
        } else if matches!(next, Some(b':' | b')' | b',' | b'=' | b';')) {
            self.index += 1;
        } else {
            self.index += 1;
            self.clear(&[UNARY, MEMBER, ANGLE]);
            self.bump(TERNARY);
            self.operator();
        }
    }

    fn angle(&mut self, newline: bool) {
        let next = self.peek(1);
        if self.jsx
            && self.expect_operand
            && next.is_some_and(|c| c.is_ascii_alphabetic() || c == b'>')
        {
            if newline && self.ended_operand {
                self.end_statement();
            }
            self.index += 1;
            self.push(Frame::JsxTag);
            return;
        }
        if matches!(next, Some(b'<' | b'=')) || self.expect_operand {
            self.index += 1;
            self.end_operand_chain();
            self.operator();
            return;
        }
        self.index += 1;
        self.bump(ANGLE);
        self.operator();
    }

    fn close_angle(&mut self) {
        let run = self
            .bytes
            .iter()
            .skip(self.index)
            .take_while(|c| **c == b'>')
            .count();
        self.index += run;
        if self.peek(0) == Some(b'=') {
            self.index += 1;
            self.end_operand_chain();
            self.operator();
            return;
        }
        let open = match self.frames.last() {
            Some(Frame::Code { chains, .. }) => chains.get(ANGLE).copied().unwrap_or(0),
            _ => 0,
        };
        if open == 0 {
            self.end_operand_chain();
            self.operator();
            return;
        }
        let closing = run.min(open);
        if let Some(Frame::Code { chains, .. }) = self.frames.last_mut()
            && let Some(count) = chains.get_mut(ANGLE)
        {
            *count -= closing;
            self.total -= closing;
        }
        self.operand();
    }
}

#[cfg(test)]
mod tests;
