use std::iter;

pub(super) fn indented(text: &str, quote: usize) -> Option<String> {
    let end = quote + closing_quote(text.get(quote..)?)? + 1;
    let line = text.get(..quote)?.rfind('\n').map_or(0, |at| at + 1);
    let margin: String = iter::repeat_n(' ', text.get(line..quote)?.chars().count()).collect();
    let scalar = text.get(quote..end)?;
    let mut out = text.get(..quote)?.to_owned();
    let mut moved = false;
    for (index, line) in scalar.split_inclusive('\n').enumerate() {
        if index > 0 && !line.trim().is_empty() && !line.starts_with(&margin) {
            moved = true;
            out.push_str(&margin);
        }
        out.push_str(line);
    }
    out.push_str(text.get(end..)?);
    moved.then_some(out)
}

fn closing_quote(scalar: &str) -> Option<usize> {
    let mut chars = scalar.char_indices().peekable();
    let (_, quote) = chars.next().filter(|(_, c)| matches!(c, '\'' | '"'))?;
    while let Some((at, c)) = chars.next() {
        if c == '\\' && quote == '"' {
            _ = chars.next();
        } else if c == quote {
            if quote == '"' || chars.next_if(|(_, next)| *next == quote).is_none() {
                return Some(at);
            }
        } else if c == '\n'
            && scalar
                .get(at + 1..)
                .is_some_and(|rest| rest.starts_with("---") || rest.starts_with("..."))
        {
            return None;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::indented;

    #[test]
    fn only_lines_left_of_the_quote_move() {
        for (text, quote, want) in [
            ("a: '\n  b,\n'\n", 3, Some("a: '\n     b,\n   '\n")),
            ("a: 'it''s\nb'\n", 3, Some("a: 'it''s\n   b'\n")),
            ("a: \"x\\\"\n\ny\"\n", 3, Some("a: \"x\\\"\n\n   y\"\n")),
            ("a: 'x\n    y'\n", 3, None),
            ("a: 'x\n", 3, None),
            ("a: 'x\n---\ny'\n", 3, None),
            ("a: b\n", 3, None),
        ] {
            assert_eq!(indented(text, quote).as_deref(), want, "{text:?}");
        }
    }
}
