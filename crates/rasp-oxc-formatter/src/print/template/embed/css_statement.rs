#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    Code,
    Text(u8),
    BlockComment,
    LineComment,
}

#[derive(Clone)]
pub(super) struct StatementScanner {
    place: Place,
    depth: u32,
    interpolations: u32,
    is_statement_start: bool,
}

impl StatementScanner {
    pub(super) fn new() -> Self {
        Self { place: Place::Code, depth: 0, interpolations: 0, is_statement_start: true }
    }

    pub(super) fn is_statement_start(&self) -> bool {
        self.is_statement_start && self.is_between_groups()
    }

    pub(super) fn statement_tail<'a>(&self, raw: &'a str) -> &'a str {
        if !self.is_statement_start() {
            return "";
        }
        let line = raw.lines().next().unwrap_or_default();
        line.match_indices(';')
            .map(|(end, _)| &line[..end])
            .find(|tail| {
                let mut scanner = self.clone();
                scanner.advance(tail);
                scanner.is_between_groups()
            })
            .filter(|tail| {
                !tail.trim_ascii().is_empty() && !tail.contains([':', '{', '}', '/', '\\'])
            })
            .unwrap_or_default()
    }

    pub(super) fn advance(&mut self, css: &str) {
        let bytes = css.as_bytes();
        let mut at = 0;
        while let Some(&byte) = bytes.get(at) {
            let next = bytes.get(at + 1).copied();
            at += match self.place {
                Place::Code => self.advance_code(byte, next),
                Place::Text(quote) => {
                    if byte == quote || byte == b'\n' {
                        self.place = Place::Code;
                    }
                    if byte == b'\\' { 2 } else { 1 }
                }
                Place::BlockComment if byte == b'*' && next == Some(b'/') => {
                    self.place = Place::Code;
                    2
                }
                Place::LineComment if byte == b'\n' => {
                    self.place = Place::Code;
                    1
                }
                Place::BlockComment | Place::LineComment => 1,
            };
        }
    }

    fn advance_code(&mut self, byte: u8, next: Option<u8>) -> usize {
        match (byte, next) {
            (b'/', Some(b'*')) => {
                self.place = Place::BlockComment;
                return 2;
            }
            (b'/', Some(b'/')) if self.depth == 0 => {
                self.place = Place::LineComment;
                return 2;
            }
            (b'#' | b'@', Some(b'{')) => {
                self.interpolations += 1;
                self.is_statement_start = false;
                return 2;
            }
            (b'}', _) if self.interpolations > 0 => self.interpolations -= 1,
            (b';' | b'{' | b'}', _) if self.depth == 0 => self.is_statement_start = true,
            _ if byte.is_ascii_whitespace() => {}
            _ => {
                self.is_statement_start = false;
                match byte {
                    b'"' | b'\'' => self.place = Place::Text(byte),
                    b'(' => self.depth += 1,
                    b')' => self.depth = self.depth.saturating_sub(1),
                    b'\\' => return 2,
                    _ => {}
                }
            }
        }
        1
    }

    fn is_between_groups(&self) -> bool {
        self.place == Place::Code && self.depth == 0 && self.interpolations == 0
    }
}

#[cfg(test)]
mod tests {
    use super::StatementScanner;

    fn tail<'a>(before: &str, after: &'a str) -> &'a str {
        let mut scanner = StatementScanner::new();
        scanner.advance(before);
        scanner.statement_tail(after)
    }

    #[test]
    fn a_placeholder_that_starts_a_statement_has_a_tail() {
        for before in
            ["", "\n  ", "a: b;", "a {", "a {}\n", "/* c */ ", "// \"c;\r\n", "a: \"é;\";"]
        {
            assert_eq!(tail(before, " 1s ease;\n b;"), " 1s ease", "{before}");
        }
        assert_eq!(tail("", " f(a, 1) \"x; y\" b;"), " f(a, 1) \"x; y\" b");
    }

    #[test]
    fn a_placeholder_elsewhere_has_none() {
        for before in [
            "a: ",
            "a: \"b; ",
            "a: url(b;",
            "/* a; ",
            "// a; ",
            "a: #{$b}",
            "a: #{",
            "a: \"\\\"; ",
            "a\\;",
        ] {
            assert_eq!(tail(before, " b;"), "", "{before}");
        }
        for after in
            ["", ";", " ;", "\n b;", " b", ": c;", " { a: b; }", " \"b;", " a/b;", " b\\ ;"]
        {
            assert_eq!(tail("", after), "", "{after}");
        }
    }
}
