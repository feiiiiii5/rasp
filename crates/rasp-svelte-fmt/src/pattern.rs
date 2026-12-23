const RESERVED_WORDS: [&str; 37] = [
    "break",
    "case",
    "catch",
    "class",
    "const",
    "continue",
    "debugger",
    "default",
    "delete",
    "do",
    "else",
    "enum",
    "export",
    "extends",
    "false",
    "finally",
    "for",
    "function",
    "if",
    "import",
    "in",
    "instanceof",
    "new",
    "null",
    "return",
    "super",
    "switch",
    "this",
    "throw",
    "true",
    "try",
    "typeof",
    "var",
    "void",
    "while",
    "with",
    "yield",
];

pub(crate) fn expand(text: &str) -> Option<String> {
    let mut reader = Reader { rest: text };
    let mut out = reader.pattern()?;
    reader.skip_space();
    if let Some(annotation) = reader.rest.strip_prefix(':') {
        out.push_str(": ");
        out.push_str(annotation.trim());
    } else if !reader.rest.is_empty() {
        return None;
    }
    Some(out)
}

pub(crate) fn is_annotated(text: &str) -> bool {
    let mut reader = Reader { rest: text };
    reader.pattern().is_some() && reader.eat(':')
}

struct Reader<'t> {
    rest: &'t str,
}

pub(crate) fn is_identifier(code: &str) -> bool {
    code.chars().all(is_name)
        && !code.is_empty()
        && !code.starts_with(|c: char| c.is_ascii_digit())
        && !RESERVED_WORDS.contains(&code)
}

pub(crate) fn is_name(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '$')
}

impl<'t> Reader<'t> {
    fn skip_space(&mut self) {
        self.rest = self.rest.trim_start();
    }

    fn eat(&mut self, expected: char) -> bool {
        self.skip_space();
        if let Some(rest) = self.rest.strip_prefix(expected) {
            self.rest = rest;
            return true;
        }
        false
    }

    fn take(&mut self, end: usize) -> Option<&'t str> {
        let (taken, rest) = self.rest.split_at_checked(end)?;
        self.rest = rest;
        Some(taken)
    }

    fn name(&mut self) -> Option<&'t str> {
        self.skip_space();
        let end = self.rest.find(|c| !is_name(c)).unwrap_or(self.rest.len());
        let name = self.take(end)?;
        (!name.is_empty()).then_some(name)
    }

    fn binding(&mut self) -> Option<&'t str> {
        self.name().filter(|name| is_identifier(name))
    }

    fn string(&mut self) -> Option<&'t str> {
        self.skip_space();
        let quote = self
            .rest
            .chars()
            .next()
            .filter(|c| matches!(c, '"' | '\''))?;
        let mut escaped = false;
        let end = self.rest.char_indices().skip(1).find_map(|(at, c)| {
            if escaped {
                escaped = false;
                return None;
            }
            escaped = c == '\\';
            (c == quote).then_some(at + 1)
        })?;
        self.take(end)
    }

    fn pattern(&mut self) -> Option<String> {
        self.skip_space();
        match self.rest.chars().next()? {
            '[' => self.array(false),
            '{' => self.object(false),
            _ => Some(format!(" {}", self.binding()?)),
        }
    }

    fn value(&mut self) -> Option<String> {
        self.skip_space();
        match self.rest.chars().next()? {
            '[' => self.array(true),
            '{' => self.object(true),
            '"' | '\'' => Some(format!(" {}", self.string()?)),
            c if c.is_ascii_digit() => {
                let end = self
                    .rest
                    .find(|c: char| !is_name(c) && c != '.')
                    .unwrap_or(self.rest.len());
                if !self
                    .rest
                    .get(..end)?
                    .chars()
                    .all(|c| c.is_ascii_digit() || c == '.')
                {
                    return None;
                }
                Some(format!(" {}", self.take(end)?))
            }
            _ => Some(format!(" {}", self.name()?)),
        }
    }

    fn element(&mut self, is_value: bool) -> Option<String> {
        if is_value {
            return self.value();
        }
        self.skip_space();
        if let Some(rest) = self.rest.strip_prefix("...") {
            self.rest = rest;
            return Some(format!(" ...{}", self.pattern()?.trim_start()));
        }
        let pattern = self.pattern()?;
        self.with_default(pattern)
    }

    fn with_default(&mut self, pattern: String) -> Option<String> {
        if self.eat('=') {
            return Some(format!("{pattern} ={}", self.value()?));
        }
        Some(pattern)
    }

    fn array(&mut self, is_value: bool) -> Option<String> {
        if !self.eat('[') {
            return None;
        }
        let mut elements = Vec::new();
        loop {
            if self.eat(']') {
                break;
            }
            if self.eat(',') {
                elements.push(" ".to_owned());
                continue;
            }
            elements.push(self.element(is_value)?);
            if self.eat(']') {
                break;
            }
            if !self.eat(',') {
                return None;
            }
        }
        let ends_in_hole = elements.last().is_some_and(|last| last == " ");
        let joined = elements.join(",");
        let end = if is_value && ends_in_hole { ",]" } else { "]" };
        Some(format!(" [{}{end}", joined.get(1..).unwrap_or_default()))
    }

    fn object(&mut self, is_value: bool) -> Option<String> {
        if !self.eat('{') {
            return None;
        }
        let mut properties = Vec::new();
        loop {
            if self.eat('}') {
                break;
            }
            properties.push(self.property(is_value)?);
            if self.eat('}') {
                break;
            }
            if !self.eat(',') {
                return None;
            }
        }
        Some(format!(" {{{} }}", properties.join(",")))
    }

    fn key(&mut self) -> Option<&'t str> {
        self.skip_space();
        if self.rest.starts_with(['"', '\'']) {
            self.string()
        } else {
            self.name()
        }
    }

    fn property(&mut self, is_value: bool) -> Option<String> {
        self.skip_space();
        if !is_value && self.rest.starts_with("...") {
            return self.element(false);
        }
        if self.eat('[') {
            let key = self.key()?;
            if !self.eat(']') || !self.eat(':') {
                return None;
            }
            return Some(format!(" [{key}]:{}", self.element(is_value)?));
        }
        let key = self.key()?;
        if self.eat(':') {
            let element = self.element(is_value)?;
            let target = element.trim_start().split(' ').next();
            return Some(if !is_value && target == Some(key) {
                element
            } else {
                format!(" {key}:{element}")
            });
        }
        if is_value {
            return Some(format!(" {key}: {key}"));
        }
        self.with_default(format!(" {key}"))
    }
}
