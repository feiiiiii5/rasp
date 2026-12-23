use crate::lang::{CommentStyle, Lang};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Comment {
    pub(crate) start: usize,
    pub(crate) end: usize,
    pub(crate) body: String,
}

#[derive(Debug, Clone, Copy)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent per-language syntax switches"
)]
struct Syntax {
    line: &'static [&'static str],
    block_open: &'static str,
    block_close: &'static str,
    nested: bool,
    quotes: &'static [u8],
    hash_needs_space: bool,
    triple_quotes: bool,
    escapes_outside_strings: bool,
    javascript: bool,
}

#[derive(Debug, Default)]
pub(crate) struct Lexed {
    pub(crate) comments: Vec<Comment>,
    pub(crate) strings: Vec<(usize, usize)>,
}

impl Lexed {
    pub(crate) fn in_string(&self, at: usize) -> bool {
        let after = self.strings.partition_point(|&(start, _)| start <= at);
        after
            .checked_sub(1)
            .and_then(|index| self.strings.get(index))
            .is_some_and(|&(_, end)| at < end)
    }

    pub(crate) fn comment_at(&self, at: usize) -> Option<&Comment> {
        let after = self.comments.partition_point(|comment| comment.start <= at);
        after
            .checked_sub(1)
            .and_then(|index| self.comments.get(index))
            .filter(|comment| at < comment.end)
    }

    fn shifted(self, by: usize) -> Self {
        Self {
            comments: self
                .comments
                .into_iter()
                .map(|comment| Comment {
                    start: comment.start + by,
                    end: comment.end + by,
                    body: comment.body,
                })
                .collect(),
            strings: self
                .strings
                .into_iter()
                .map(|(start, end)| (start + by, end + by))
                .collect(),
        }
    }
}

const CLIKE: Syntax = Syntax {
    line: &["//"],
    block_open: "/*",
    block_close: "*/",
    nested: false,
    quotes: b"\"'`",
    hash_needs_space: false,
    triple_quotes: false,
    escapes_outside_strings: true,
    javascript: false,
};

const SCRIPT: Syntax = Syntax {
    javascript: true,
    ..CLIKE
};

pub(crate) fn find(text: &str, lang: Lang) -> Vec<Comment> {
    lex(text, lang).comments
}

pub(crate) fn lex(text: &str, lang: Lang) -> Lexed {
    let rust = lang == Lang::Rust;
    match lang.comment_style() {
        CommentStyle::CLike => scan(
            text,
            Syntax {
                nested: rust,
                quotes: if rust { b"\"" } else { CLIKE.quotes },
                javascript: lang.is_js_family(),
                ..CLIKE
            },
            rust,
        ),
        CommentStyle::Hash => scan(
            text,
            Syntax {
                line: &["#"],
                block_open: "",
                block_close: "",
                nested: false,
                quotes: b"\"'",
                hash_needs_space: true,
                triple_quotes: false,
                escapes_outside_strings: false,
                javascript: false,
            },
            false,
        ),
        CommentStyle::HashPython => scan(
            text,
            Syntax {
                line: &["#"],
                block_open: "",
                block_close: "",
                nested: false,
                quotes: b"\"'",
                hash_needs_space: false,
                triple_quotes: true,
                escapes_outside_strings: false,
                javascript: false,
            },
            false,
        ),
        CommentStyle::Sql => scan(
            text,
            Syntax {
                line: &["--"],
                block_open: "/*",
                block_close: "*/",
                nested: false,
                quotes: b"'\"",
                hash_needs_space: false,
                triple_quotes: false,
                escapes_outside_strings: false,
                javascript: false,
            },
            false,
        ),
        CommentStyle::Markup => Lexed {
            comments: markup(text),
            strings: Vec::new(),
        },
        CommentStyle::MarkupWithScript => {
            let mut found = Lexed {
                comments: markup(text),
                strings: Vec::new(),
            };
            let mut blocks = script_blocks(text);
            blocks.sort_unstable();
            for (start, end) in blocks {
                if let Some(inner) = text.get(start..end) {
                    let lexed = scan(inner, SCRIPT, false).shifted(start);
                    found.comments.extend(lexed.comments);
                    found.strings.extend(lexed.strings);
                }
            }
            found.comments.sort_by_key(|comment| comment.start);
            found
        }
        CommentStyle::None => Lexed::default(),
    }
}

fn markup(text: &str) -> Vec<Comment> {
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(open) = text.get(from..).and_then(|rest| rest.find("<!--")) {
        let start = from + open;
        let end = text
            .get(start + 4..)
            .and_then(|rest| rest.find("-->"))
            .map_or(text.len(), |close| start + 4 + close + 3);
        let body = text.get(start..end).unwrap_or("").to_owned();
        found.push(Comment { start, end, body });
        from = end;
    }
    found
}

fn script_blocks(text: &str) -> Vec<(usize, usize)> {
    let mut blocks = Vec::new();
    let mut from = 0;
    while let Some(open) = text.get(from..).and_then(|rest| rest.find("<script")) {
        let tag = from + open;
        let Some(body_start) = text
            .get(tag..)
            .and_then(|rest| rest.find('>'))
            .map(|gt| tag + gt + 1)
        else {
            break;
        };
        let body_end = text
            .get(body_start..)
            .and_then(|rest| rest.find("</script"))
            .map_or(text.len(), |close| body_start + close);
        blocks.push((body_start, body_end));
        from = body_end;
    }
    if text.starts_with("---")
        && let Some(close) = text.get(3..).and_then(|rest| rest.find("\n---"))
    {
        blocks.push((3, 3 + close));
    }
    blocks
}

fn scan(text: &str, syntax: Syntax, rust: bool) -> Lexed {
    let mut lexer = Lexer {
        text,
        bytes: text.as_bytes(),
        syntax,
        rust,
        found: Lexed::default(),
        end: 0,
        last: None,
    };
    lexer.code(0, false);
    lexer.found
}

struct Lexer<'a> {
    text: &'a str,
    bytes: &'a [u8],
    syntax: Syntax,
    rust: bool,
    found: Lexed,
    end: usize,
    last: Option<usize>,
}

impl Lexer<'_> {
    fn code(&mut self, from: usize, until_brace: bool) {
        let (bytes, syntax, rust) = (self.bytes, self.syntax, self.rust);
        let mut depth = 0_usize;
        let mut i = from;
        while let Some(&byte) = bytes.get(i) {
            if syntax.escapes_outside_strings && byte == b'\\' {
                self.last = Some(i);
                i += 2;
                continue;
            }
            if let Some(next) = self.literal(i) {
                i = self.string(i, next);
                continue;
            }
            if syntax.javascript && byte == b'`' {
                i = self.template(i);
                self.last = i.checked_sub(1);
                continue;
            }
            if syntax.javascript && byte == b'/' && starts_regex(bytes, i, self.last) {
                i = self.string(i, skip_regex(bytes, i));
                continue;
            }
            if syntax.quotes.contains(&byte) {
                if !(rust || syntax.quotes == CLIKE.quotes)
                    || byte != b'\''
                    || !is_identifier_before(bytes, i)
                {
                    let multiline = byte == b'`' || (byte == b'"' && !syntax.javascript);
                    i = self.string(i, skip_quoted(bytes, i, byte, multiline));
                    continue;
                }
                self.last = Some(i);
                i += 1;
                continue;
            }
            if until_brace {
                match byte {
                    b'{' => depth += 1,
                    b'}' if depth == 0 => {
                        self.end = i + 1;
                        return;
                    }
                    b'}' => depth -= 1,
                    _ => {}
                }
            }
            if let Some(end) = self.comment(i) {
                self.found.comments.push(make(self.text, i, end));
                i = end;
                continue;
            }
            if !byte.is_ascii_whitespace() {
                self.last = Some(i);
            }
            i += 1;
        }
        self.end = bytes.len();
    }

    fn string(&mut self, start: usize, end: usize) -> usize {
        self.found.strings.push((start, end));
        self.last = end.checked_sub(1);
        end
    }

    fn literal(&self, i: usize) -> Option<usize> {
        if self.rust {
            return rust_literal(self.bytes, i);
        }
        if self.syntax.triple_quotes {
            return triple_string(self.bytes, i);
        }
        None
    }

    fn template(&mut self, open: usize) -> usize {
        let bytes = self.bytes;
        let mut segment = open;
        let mut i = open + 1;
        while let Some(&byte) = bytes.get(i) {
            match byte {
                b'\\' => i += 2,
                b'`' => {
                    self.found.strings.push((segment, i + 1));
                    return i + 1;
                }
                b'$' if bytes.get(i + 1) == Some(&b'{') => {
                    self.found.strings.push((segment, i + 2));
                    self.last = Some(i + 1);
                    self.code(i + 2, true);
                    i = self.end;
                    segment = i.saturating_sub(1);
                }
                _ => i += 1,
            }
        }
        self.found.strings.push((segment, bytes.len()));
        bytes.len()
    }

    fn comment(&self, i: usize) -> Option<usize> {
        let (bytes, syntax) = (self.bytes, self.syntax);
        let rest = bytes.get(i..)?;
        if !syntax.block_open.is_empty() && rest.starts_with(syntax.block_open.as_bytes()) {
            return Some(block_end(bytes, i, syntax));
        }
        let marker = syntax
            .line
            .iter()
            .find(|marker| rest.starts_with(marker.as_bytes()))?;
        let preceded_ok = !syntax.hash_needs_space
            || i == 0
            || bytes.get(i - 1).is_some_and(u8::is_ascii_whitespace);
        if !preceded_ok || (marker == &"#" && self.rust) {
            return None;
        }
        Some(memchr::memchr(b'\n', rest).map_or(bytes.len(), |nl| i + nl))
    }
}

fn make(text: &str, start: usize, end: usize) -> Comment {
    Comment {
        start,
        end,
        body: text.get(start..end).unwrap_or("").trim_end().to_owned(),
    }
}

fn is_identifier_before(bytes: &[u8], i: usize) -> bool {
    i > 0
        && bytes
            .get(i - 1)
            .is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_')
}

fn skip_quoted(bytes: &[u8], start: usize, quote: u8, multiline: bool) -> usize {
    let mut i = start + 1;
    while let Some(&byte) = bytes.get(i) {
        if byte == b'\\' {
            i += 2;
            continue;
        }
        if byte == quote {
            return i + 1;
        }
        if byte == b'\n' && !multiline {
            return i;
        }
        i += 1;
    }
    bytes.len()
}

const REGEX_KEYWORDS: &[&[u8]] = &[
    b"return",
    b"typeof",
    b"case",
    b"do",
    b"else",
    b"in",
    b"of",
    b"new",
    b"delete",
    b"void",
    b"throw",
    b"instanceof",
    b"yield",
    b"await",
];

fn starts_regex(bytes: &[u8], i: usize, last: Option<usize>) -> bool {
    if matches!(bytes.get(i + 1), Some(b'/' | b'*')) {
        return false;
    }
    let Some(last) = last else {
        return true;
    };
    let before = bytes.get(..i).unwrap_or(&[]);
    let Some(&previous) = before.get(last) else {
        return true;
    };
    if b"(,=:[!&|?{};+-*%>~^".contains(&previous) {
        return true;
    }
    if !(previous.is_ascii_alphanumeric() || previous == b'_' || previous == b'$') {
        return false;
    }
    let word_start = before
        .get(..=last)
        .unwrap_or(&[])
        .iter()
        .rposition(|b| !(b.is_ascii_alphanumeric() || *b == b'_' || *b == b'$'))
        .map_or(0, |at| at + 1);
    before
        .get(word_start..=last)
        .is_some_and(|word| REGEX_KEYWORDS.contains(&word))
}

fn skip_regex(bytes: &[u8], start: usize) -> usize {
    let mut class = false;
    let mut i = start + 1;
    while let Some(&byte) = bytes.get(i) {
        match byte {
            b'\\' => i += 2,
            b'\n' => return i,
            b'[' => {
                class = true;
                i += 1;
            }
            b']' => {
                class = false;
                i += 1;
            }
            b'/' if !class => return i + 1,
            _ => i += 1,
        }
    }
    bytes.len()
}

fn triple_string(bytes: &[u8], i: usize) -> Option<usize> {
    let rest = bytes.get(i..)?;
    let fence: &[u8] = if rest.starts_with(b"\"\"\"") {
        b"\"\"\""
    } else if rest.starts_with(b"'''") {
        b"'''"
    } else {
        return None;
    };
    let body = rest.get(3..)?;
    let close = memchr::memmem::find(body, fence).map_or(bytes.len(), |at| i + 3 + at + 3);
    Some(close)
}

fn rust_literal(bytes: &[u8], i: usize) -> Option<usize> {
    let rest = bytes.get(i..)?;
    let first = *rest.first()?;
    if is_identifier_before(bytes, i) && first != b'\'' {
        return None;
    }
    if first == b'\'' {
        if rest.get(1) == Some(&b'\\') {
            let close = memchr::memchr(b'\'', rest.get(2..)?)?;
            return Some(i + 2 + close + 1);
        }
        let width = std::str::from_utf8(rest.get(1..rest.len().min(6))?)
            .ok()
            .or_else(|| std::str::from_utf8(rest.get(1..2)?).ok())
            .and_then(|s| s.chars().next())
            .map(char::len_utf8)?;
        if rest.get(1 + width) == Some(&b'\'') {
            return Some(i + 2 + width);
        }
        return Some(i + 1);
    }
    let mut j = usize::from(first == b'b' || first == b'c');
    if rest.get(j) != Some(&b'r') {
        return None;
    }
    j += 1;
    let mut hashes = 0;
    while rest.get(j) == Some(&b'#') {
        hashes += 1;
        j += 1;
    }
    if rest.get(j) != Some(&b'"') {
        return None;
    }
    let mut terminator = vec![b'"'];
    terminator.extend(std::iter::repeat_n(b'#', hashes));
    let body = rest.get(j + 1..)?;
    Some(
        memchr::memmem::find(body, &terminator)
            .map_or(bytes.len(), |at| i + j + 1 + at + terminator.len()),
    )
}

fn block_end(bytes: &[u8], start: usize, syntax: Syntax) -> usize {
    let open = syntax.block_open.as_bytes();
    let close = syntax.block_close.as_bytes();
    let mut depth = 0_usize;
    let mut i = start;
    while i < bytes.len() {
        let rest = bytes.get(i..).unwrap_or(&[]);
        if rest.starts_with(open) && (syntax.nested || depth == 0) {
            depth += 1;
            i += open.len();
        } else if rest.starts_with(close) {
            depth = depth.saturating_sub(1);
            i += close.len();
            if depth == 0 {
                return i;
            }
        } else {
            i += 1;
        }
    }
    bytes.len()
}

#[cfg(test)]
mod tests {
    use super::{find, lex};
    use crate::lang::Lang;

    fn bodies(text: &str, lang: Lang) -> Vec<String> {
        find(text, lang).into_iter().map(|c| c.body).collect()
    }

    fn strings(text: &str, lang: Lang) -> Vec<&str> {
        lex(text, lang)
            .strings
            .into_iter()
            .filter_map(|(start, end)| text.get(start..end))
            .collect()
    }

    #[test]
    fn ignores_comment_markers_inside_strings() {
        let src = "const url = \"https://x.dev\"; // real\nconst r = /a\\/\\//;";
        assert_eq!(bodies(src, Lang::JavaScript), vec!["// real"], "js");
    }

    #[test]
    fn handles_rust_lifetimes_chars_and_raw_strings() {
        let src =
            "fn f<'a>(x: &'a str) -> char { let _ = r#\"// no\"#; '/' } /* yes /* nested */ */";
        assert_eq!(
            bodies(src, Lang::Rust),
            vec!["/* yes /* nested */ */"],
            "rust"
        );
    }

    #[test]
    fn python_docstrings_are_not_comments() {
        let src = "def f():\n    \"\"\"# not a comment\"\"\"\n    return '#'  # yes\n";
        assert_eq!(bodies(src, Lang::Python), vec!["# yes"], "python");
    }

    #[test]
    fn shell_hash_needs_whitespace() {
        let src = "echo ${#arr[@]} $# # yes\n";
        assert_eq!(bodies(src, Lang::Shell), vec!["# yes"], "shell");
    }

    #[test]
    fn markup_and_vue_script() {
        let src = "<template><!-- a --></template>\n<script>\n// b\n</script>";
        assert_eq!(bodies(src, Lang::Vue), vec!["<!-- a -->", "// b"], "vue");
    }

    #[test]
    fn template_literals_split_around_expressions() {
        let src = "const t = `a ${f({ b: \"c\" }) /* d */} e`;";
        assert_eq!(
            strings(src, Lang::TypeScript),
            vec!["`a ${", "\"c\"", "} e`"],
            "segments"
        );
        assert_eq!(bodies(src, Lang::TypeScript), vec!["/* d */"], "comment");
    }

    #[test]
    fn regex_literals_hold_quotes_and_slashes() {
        let src = "const q = (v) => `'${v.replace(/'/g, `\\'`)}'`;\nconst k = `${a ?? \"\"}${/^[\\w$-]*/.exec(b)}`;\n// after\nconst r = a / b; // div\nreturn /x\\/[/]y/.test(s) // re\nconst p = [/a/, // word\n  /b%/, // kept\n];\n";
        assert_eq!(
            bodies(src, Lang::JavaScript),
            vec!["// after", "// div", "// re", "// word", "// kept"],
            "comments"
        );
        assert!(
            strings(src, Lang::JavaScript).contains(&"/x\\/[/]y/"),
            "regex"
        );
    }

    #[test]
    fn go_raw_strings_have_no_expressions() {
        let src = "var s = `${x}` // c\n";
        assert_eq!(strings(src, Lang::Go), vec!["`${x}`"], "go");
    }
}
