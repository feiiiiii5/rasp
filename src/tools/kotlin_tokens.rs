#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Token<'a> {
    text: &'a str,
    start: usize,
    on_new_line: bool,
}

enum Inside {
    Quoted(usize),
    Raw(usize),
    Template(usize),
}

const RAW: &str = "\"\"\"";

fn tokens(text: &str) -> Vec<Token<'_>> {
    let mut found = Vec::new();
    let mut inside: Vec<Inside> = Vec::new();
    let mut on_new_line = false;
    let mut start = 0;
    while let Some(rest) = text.get(start..).filter(|rest| !rest.is_empty()) {
        let first = rest.chars().next().unwrap_or_default();
        let length = match inside.last_mut() {
            Some(Inside::Quoted(needed) | Inside::Raw(needed)) if first == '$' => {
                let needed = *needed;
                let after = rest.trim_start_matches('$');
                let dollars = rest.len() - after.len();
                if dollars >= needed && after.starts_with('{') {
                    inside.push(Inside::Template(0));
                    dollars + 1
                } else {
                    dollars
                }
            }
            Some(Inside::Quoted(_)) => {
                if matches!(first, '"' | '\n') {
                    _ = inside.pop();
                }
                if first == '\\' {
                    1 + rest.chars().nth(1).map_or(0, char::len_utf8)
                } else {
                    first.len_utf8()
                }
            }
            Some(Inside::Raw(_)) => {
                let quotes = rest.len() - rest.trim_start_matches('"').len();
                if quotes >= RAW.len() {
                    _ = inside.pop();
                }
                quotes.max(first.len_utf8())
            }
            code => {
                let templated = code.is_some();
                if let Some(Inside::Template(depth)) = code {
                    match first {
                        '{' => *depth += 1,
                        '}' if *depth > 0 => *depth -= 1,
                        '}' => {
                            _ = inside.pop();
                            start += 1;
                            continue;
                        }
                        _ => {}
                    }
                }
                if first.is_whitespace() || rest.starts_with("//") || rest.starts_with("/*") {
                    let length = blank(rest, first);
                    on_new_line |= rest
                        .get(..length)
                        .is_some_and(|blank| blank.contains(['\n', '\r']));
                    start += length;
                    continue;
                }
                let length = token(rest, first);
                if !templated {
                    found.push(Token {
                        text: rest.get(..length).unwrap_or_default(),
                        start,
                        on_new_line: std::mem::take(&mut on_new_line),
                    });
                }
                if first == '"' {
                    let before = text.get(..start).unwrap_or_default();
                    let dollars = before.len() - before.trim_end_matches('$').len();
                    let needed = dollars.max(1);
                    inside.push(if length == 1 {
                        Inside::Quoted(needed)
                    } else {
                        Inside::Raw(needed)
                    });
                }
                length
            }
        };
        start += length;
    }
    found
}

fn blank(rest: &str, first: char) -> usize {
    if rest.starts_with("//") {
        return rest.find('\n').unwrap_or(rest.len());
    }
    if first.is_whitespace() {
        return first.len_utf8();
    }
    let mut depth = 0_usize;
    let mut at = 0;
    while let Some(comment) = rest.get(at..).filter(|comment| !comment.is_empty()) {
        if comment.starts_with("/*") {
            depth += 1;
            at += 2;
        } else if comment.starts_with("*/") {
            depth -= 1;
            at += 2;
            if depth == 0 {
                break;
            }
        } else {
            at += comment.chars().next().map_or(1, char::len_utf8);
        }
    }
    at
}

fn token(rest: &str, first: char) -> usize {
    let is_word = |char: char| char.is_alphanumeric() || char == '_';
    match first {
        '"' if rest.starts_with(RAW) => RAW.len(),
        '\'' => {
            let mut chars = rest.char_indices().skip(1);
            if chars.next().is_some_and(|(_, char)| char == '\\') {
                _ = chars.next();
            }
            chars
                .find(|(_, char)| matches!(char, '\'' | '\n'))
                .map_or(rest.len(), |(at, _)| at + 1)
        }
        '`' => rest
            .get(1..)
            .and_then(|name| name.find(['`', '\n']))
            .map_or(rest.len(), |at| at + 2),
        '=' if rest.starts_with("==") => 2,
        '-' if rest.starts_with("->") => 2,
        _ if is_word(first) => rest.find(|char| !is_word(char)).unwrap_or(rest.len()),
        _ => first.len_utf8(),
    }
}

const MODIFIERS: &[&str] = &[
    "private",
    "protected",
    "internal",
    "public",
    "inline",
    "external",
    "final",
    "open",
    "override",
    "abstract",
];

fn group_end(tokens: &[Token<'_>], open: usize) -> Option<usize> {
    let mut depth = 0_usize;
    for (at, token) in tokens.iter().enumerate().skip(open) {
        match token.text {
            "(" | "[" | "{" => depth += 1,
            ")" | "]" | "}" => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(at);
                }
            }
            _ => {}
        }
    }
    None
}

fn after_annotation(tokens: &[Token<'_>], at: usize) -> Option<usize> {
    let text = |at: usize| tokens.get(at).map(|token| token.text);
    let mut next = at + 1;
    if text(next) == Some("[") {
        return Some(group_end(tokens, next)? + 1);
    }
    next += 1;
    while matches!(text(next), Some("." | ":")) {
        next += 2;
        if text(next - 1) == Some("[") {
            return Some(group_end(tokens, next - 1)? + 1);
        }
    }
    if text(next) == Some("(") {
        next = group_end(tokens, next)? + 1;
    }
    Some(next)
}

fn starts_accessor(tokens: &[Token<'_>], mut at: usize) -> Option<bool> {
    let mut modified = false;
    loop {
        let word = tokens.get(at)?.text;
        if word == "@" {
            at = after_annotation(tokens, at)?;
        } else if MODIFIERS.contains(&word) {
            modified = true;
            at += 1;
        } else {
            break;
        }
    }
    let name = tokens.get(at)?.text;
    if !matches!(name, "get" | "set") {
        return Some(false);
    }
    let Some(next) = tokens.get(at + 1) else {
        return Some(true);
    };
    if next.text != "(" {
        return Some(modified || next.on_new_line || matches!(next.text, ";" | "}"));
    }
    let end = group_end(tokens, at + 1)?;
    let parameters = tokens.get(at + 2..end)?;
    let declared = parameters.first().map_or(name == "get", |first| {
        name == "set"
            && first
                .text
                .starts_with(|char: char| char.is_alphabetic() || matches!(char, '_' | '`'))
            && parameters
                .get(1)
                .is_none_or(|second| matches!(second.text, ":" | ","))
    });
    let has_body = tokens
        .get(end + 1)
        .is_some_and(|body| matches!(body.text, "=" | "{" | ":"));
    Some(modified || (declared && has_body))
}

fn ends_empty_body(tokens: &[Token<'_>], semicolon: usize) -> bool {
    let Some(before) = tokens.get(..semicolon) else {
        return false;
    };
    let Some(last) = before.last() else {
        return true;
    };
    if last.text != ")" {
        return matches!(last.text, "else" | "->" | "do");
    }
    let mut depth = 0_usize;
    let open = before.iter().rposition(|token| {
        match token.text {
            ")" => depth += 1,
            "(" => depth -= 1,
            _ => {}
        }
        depth == 0
    });
    open.and_then(|open| before.get(open.checked_sub(1)?))
        .is_some_and(|word| matches!(word.text, "while" | "for" | "if"))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct AccessorSemicolon {
    pub(super) start: usize,
    pub(super) split: bool,
}

pub(super) fn accessor_semicolons(text: &str) -> Vec<AccessorSemicolon> {
    let tokens = tokens(text);
    tokens
        .iter()
        .enumerate()
        .filter(|(at, token)| {
            token.text == ";"
                && starts_accessor(&tokens, at + 1) == Some(true)
                && !ends_empty_body(&tokens, *at)
        })
        .filter_map(|(at, token)| {
            Some(AccessorSemicolon {
                start: token.start,
                split: tokens.get(at + 1)?.on_new_line,
            })
        })
        .collect()
}

pub(super) fn empty_else_branches(text: &str) -> usize {
    tokens(text)
        .windows(2)
        .filter(
            |pair| matches!(pair, [first, second] if first.text == "else" && second.text == ";"),
        )
        .count()
}

#[cfg(test)]
mod tests {
    use super::{AccessorSemicolon, accessor_semicolons, empty_else_branches, tokens};

    fn found(text: &str) -> Vec<(usize, bool)> {
        accessor_semicolons(text)
            .into_iter()
            .map(|AccessorSemicolon { start, split }| (start, split))
            .collect()
    }

    #[test]
    fn an_accessor_after_a_semicolon_is_found() {
        for text in [
            "a; get() = 1",
            "a; get(): Int = 1",
            "a; get() { return 1 }",
            "a; set(v) { field = v }",
            "a; set(`v`: Int) { field = v }",
            "a; private set",
            "a; private set\n b",
            "a; /* c */ @Suppress(\"a;b\") internal set(v) { }",
            "a; @field:Foo @[Bar Baz(1)] @a.b.C set",
            "a; set }",
        ] {
            assert_eq!(found(text), [(1, false)], "{text}");
            let split = text.replacen("; ", ";\n", 1);
            assert_eq!(found(&split), [(1, true)], "{split}");
        }
        assert_eq!(found("a; // set\r\n private set"), [(1, true)]);
        assert_eq!(found("a; /* 1\n2 */ private set"), [(1, true)]);
    }

    #[test]
    fn a_string_with_more_dollars_keeps_a_lone_brace_as_text() {
        for text in [
            "a = $$\"\"\"${it's}\"\"\"; private set",
            "a = $$\"${it's}\"; private set",
            "a = $$\"$$${b(\"}\")}\"; private set",
            "a = \"$ $$ $b\"; private set",
        ] {
            assert_eq!(found(text), [(text.find(';').unwrap(), false)], "{text}");
        }
    }

    #[test]
    fn a_call_a_loop_without_a_body_and_text_are_left_alone() {
        for text in [
            "while (queue.poll() != null); set(0)",
            "while (queue.poll() != null);\nset(v) { }",
            "for (i in (1..2)); set(v) { }",
            "if (a());\nset(v) { }",
            "if (a) b else; set(v) { }",
            "a; set(0)",
            "a; set(v)",
            "a; get() == 1",
            "a; get().b()",
            "a; set = 1",
            "a; private val set = 1",
            "a; settle()",
            "\"\"\"a;\n private set\"\"\"",
            "\"\"\"a \"\" ${b(\"\"\"c;\"\"\")};\n private set\"\"\"\"",
            "\"a; private set\"",
            "\"\\\"; private set\"",
            "\"${\"}\"}; private set\"",
            "\"${a { '\"' }; get() = 1}; private set\"",
            "// a; private set",
            "/* /* */ a; private set */",
            "`a; private set`",
            "';'; b",
        ] {
            assert_eq!(found(text), [], "{text}");
        }
    }

    #[test]
    fn code_after_text_is_still_read() {
        for text in [
            "'\"'; private set",
            "'\\''; private set",
            "'\\u0022'; private set",
            "\"$\"; private set",
            "\"\"; private set",
            "\"\"\"\"\"\"\"; private set",
            "\"\"\"\\\"\"\"; private set",
            "\"${a{\"}\"}}\"; private set",
            "/* /* */ */ a; private set",
            "while (a) { }; private set",
            "foo(1); private set",
            "val a: List<Int>; get() = b",
        ] {
            assert_eq!(found(text).len(), 1, "{text}");
        }
    }

    #[test]
    fn odd_text_is_read_to_its_end() {
        for text in [
            "\"${", "'", "'\\", "`", "/*", "\"\"\"", "}", ")", "\\", "\"\\",
        ] {
            drop(tokens(text));
            assert_eq!(found(&format!("{text};")), [], "{text}");
        }
        assert_eq!(found(&"\"${".repeat(100_000)), []);
        assert_eq!(
            empty_else_branches("if (a) b else ; c else /* d */; \"else;\""),
            2
        );
    }
}
