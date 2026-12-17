#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Entry {
    pub(crate) key: String,
    pub(crate) value: String,
    pub(crate) line: usize,
    pub(crate) comments: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ParseError {
    pub(crate) line: usize,
    pub(crate) message: String,
}

fn valid_key(key: &str) -> bool {
    let mut chars = key.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.' || c == '-')
}

fn unescape(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('t') => out.push('\t'),
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
    out
}

fn closing(text: &str, quote: char) -> Option<usize> {
    let mut escaped = false;
    for (at, c) in text.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if c == '\\' && quote == '"' {
            escaped = true;
            continue;
        }
        if c == quote {
            return Some(at);
        }
    }
    None
}

pub(crate) fn parse(text: &str) -> (Vec<Entry>, Vec<ParseError>) {
    let lines: Vec<&str> = text.lines().collect();
    let mut entries = Vec::new();
    let mut errors = Vec::new();
    let mut comments: Vec<String> = Vec::new();
    let mut index = 0;
    while let Some(raw) = lines.get(index) {
        let number = index + 1;
        index += 1;
        let line = raw.trim_start_matches('\u{feff}').trim();
        if line.is_empty() {
            comments.clear();
            continue;
        }
        if let Some(comment) = line.strip_prefix('#') {
            comments.push(comment.trim().to_owned());
            continue;
        }
        let line = line.strip_prefix("export ").map_or(line, str::trim_start);
        let Some((key, rest)) = line
            .split_once('=')
            .or_else(|| line.split_once(':').filter(|(k, _)| !k.contains(' ')))
        else {
            errors.push(ParseError {
                line: number,
                message: "expected KEY=VALUE".to_owned(),
            });
            comments.clear();
            continue;
        };
        let key = key.trim();
        if !valid_key(key) {
            errors.push(ParseError {
                line: number,
                message: "invalid variable name; use letters, digits and underscores".to_owned(),
            });
            comments.clear();
            continue;
        }
        let rest = rest.trim_start();
        let value = if let Some(quote @ ('"' | '\'' | '`')) = rest.chars().next() {
            let mut body = rest.get(1..).unwrap_or_default().to_owned();
            loop {
                if let Some(end) = closing(&body, quote) {
                    let inner = body.get(..end).unwrap_or_default();
                    let value = if quote == '"' {
                        unescape(inner)
                    } else {
                        inner.to_owned()
                    };
                    break Some(value);
                }
                let Some(next) = lines.get(index) else {
                    break None;
                };
                body.push('\n');
                body.push_str(next);
                index += 1;
            }
        } else {
            let cut = rest
                .find(" #")
                .or_else(|| rest.find("\t#"))
                .unwrap_or(rest.len());
            Some(rest.get(..cut).unwrap_or(rest).trim().to_owned())
        };
        if let Some(value) = value {
            entries.push(Entry {
                key: key.to_owned(),
                value,
                line: number,
                comments: std::mem::take(&mut comments),
            });
        } else {
            errors.push(ParseError {
                line: number,
                message: "quoted value is never closed".to_owned(),
            });
            comments.clear();
        }
    }
    (entries, errors)
}

pub(crate) fn is_placeholder(value: &str) -> bool {
    let lower = value.trim().to_ascii_lowercase();
    lower.is_empty()
        || (lower.starts_with('<') && lower.ends_with('>'))
        || (lower.starts_with("${") && lower.ends_with('}'))
        || lower
            .chars()
            .all(|c| c == 'x' || c == '*' || c == '.' || c == '-' || c == '_')
        || [
            "changeme",
            "change-me",
            "change_me",
            "your",
            "example",
            "placeholder",
            "replace",
            "secret",
            "todo",
            "xxx",
            "...",
        ]
        .iter()
        .any(|word| lower.contains(word))
}

#[cfg(test)]
mod tests {
    use super::{is_placeholder, parse};

    #[test]
    fn parses_quotes_exports_comments_and_multiline() {
        let text = "# @type=int\nexport PORT=3000 # trailing\nNAME='a # b'\nMULTI=\"one\ntwo\\tx\"\n\nBAD LINE\nEMPTY=\n";
        let (entries, errors) = parse(text);
        let pairs: Vec<(&str, &str, usize)> = entries
            .iter()
            .map(|e| (e.key.as_str(), e.value.as_str(), e.line))
            .collect();
        assert_eq!(
            pairs,
            [
                ("PORT", "3000", 2),
                ("NAME", "a # b", 3),
                ("MULTI", "one\ntwo\tx", 4),
                ("EMPTY", "", 8)
            ],
            "entries"
        );
        assert_eq!(
            entries.first().map(|e| e.comments.clone()),
            Some(vec!["@type=int".to_owned()]),
            "comments"
        );
        assert_eq!(errors.len(), 1, "one bad line");
        assert_eq!(errors.first().map(|e| e.line), Some(7), "bad line number");
    }

    #[test]
    fn spots_placeholders() {
        assert!(is_placeholder("<your-token>"), "angle");
        assert!(is_placeholder("changeme"), "word");
        assert!(is_placeholder("xxxx"), "x");
        assert!(!is_placeholder("sk_live_4f9a8b7c"), "real looking");
    }
}
