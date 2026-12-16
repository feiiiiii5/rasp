use crate::lang::CommentStyle;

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
};

pub(crate) fn find(text: &str, style: CommentStyle, rust: bool) -> Vec<Comment> {
    match style {
        CommentStyle::CLike => scan(
            text,
            Syntax {
                nested: rust,
                quotes: if rust { b"\"" } else { CLIKE.quotes },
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
            },
            false,
        ),
        CommentStyle::Markup => markup(text),
        CommentStyle::MarkupWithScript => {
            let mut found = markup(text);
            for (start, end) in script_blocks(text) {
                if let Some(inner) = text.get(start..end) {
                    found.extend(
                        scan(inner, CLIKE, false)
                            .into_iter()
                            .map(|comment| Comment {
                                start: comment.start + start,
                                end: comment.end + start,
                                body: comment.body,
                            }),
                    );
                }
            }
            found
        }
        CommentStyle::None => Vec::new(),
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

fn scan(text: &str, syntax: Syntax, rust: bool) -> Vec<Comment> {
    let bytes = text.as_bytes();
    let mut found = Vec::new();
    let mut i = 0;
    while let Some(&byte) = bytes.get(i) {
        if syntax.escapes_outside_strings && byte == b'\\' {
            i += 2;
            continue;
        }
        if rust && let Some(next) = rust_literal(bytes, i) {
            i = next;
            continue;
        }
        if syntax.triple_quotes
            && let Some(next) = triple_string(bytes, i)
        {
            i = next;
            continue;
        }
        if syntax.quotes.contains(&byte) {
            if !(rust || syntax.quotes == CLIKE.quotes)
                || byte != b'\''
                || !is_identifier_before(bytes, i)
            {
                i = skip_quoted(bytes, i, byte);
                continue;
            }
            i += 1;
            continue;
        }
        if !syntax.block_open.is_empty()
            && bytes
                .get(i..)
                .is_some_and(|rest| rest.starts_with(syntax.block_open.as_bytes()))
        {
            let end = block_end(bytes, i, syntax);
            found.push(make(text, i, end));
            i = end;
            continue;
        }
        if let Some(marker) = syntax.line.iter().find(|marker| {
            bytes
                .get(i..)
                .is_some_and(|rest| rest.starts_with(marker.as_bytes()))
        }) {
            let preceded_ok = !syntax.hash_needs_space
                || i == 0
                || bytes.get(i - 1).is_some_and(u8::is_ascii_whitespace);
            if preceded_ok && !(marker == &"#" && rust) {
                let end = memchr::memchr(b'\n', bytes.get(i..).unwrap_or(&[]))
                    .map_or(bytes.len(), |nl| i + nl);
                found.push(make(text, i, end));
                i = end;
                continue;
            }
        }
        i += 1;
    }
    found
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

fn skip_quoted(bytes: &[u8], start: usize, quote: u8) -> usize {
    let mut i = start + 1;
    while let Some(&byte) = bytes.get(i) {
        if byte == b'\\' {
            i += 2;
            continue;
        }
        if byte == quote {
            return i + 1;
        }
        if byte == b'\n' && quote != b'`' && quote != b'"' {
            return i;
        }
        i += 1;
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
    use super::find;
    use crate::lang::CommentStyle;

    fn bodies(text: &str, style: CommentStyle, rust: bool) -> Vec<String> {
        find(text, style, rust)
            .into_iter()
            .map(|c| c.body)
            .collect()
    }

    #[test]
    fn ignores_comment_markers_inside_strings() {
        let src = "const url = \"https://x.dev\"; // real\nconst r = /a\\/\\//;";
        assert_eq!(
            bodies(src, CommentStyle::CLike, false),
            vec!["// real"],
            "js"
        );
    }

    #[test]
    fn handles_rust_lifetimes_chars_and_raw_strings() {
        let src =
            "fn f<'a>(x: &'a str) -> char { let _ = r#\"// no\"#; '/' } /* yes /* nested */ */";
        assert_eq!(
            bodies(src, CommentStyle::CLike, true),
            vec!["/* yes /* nested */ */"],
            "rust"
        );
    }

    #[test]
    fn python_docstrings_are_not_comments() {
        let src = "def f():\n    \"\"\"# not a comment\"\"\"\n    return '#'  # yes\n";
        assert_eq!(
            bodies(src, CommentStyle::HashPython, false),
            vec!["# yes"],
            "python"
        );
    }

    #[test]
    fn shell_hash_needs_whitespace() {
        let src = "echo ${#arr[@]} $# # yes\n";
        assert_eq!(
            bodies(src, CommentStyle::Hash, false),
            vec!["# yes"],
            "shell"
        );
    }

    #[test]
    fn markup_and_vue_script() {
        let src = "<template><!-- a --></template>\n<script>\n// b\n</script>";
        assert_eq!(
            bodies(src, CommentStyle::MarkupWithScript, false),
            vec!["<!-- a -->", "// b"],
            "vue"
        );
    }
}
