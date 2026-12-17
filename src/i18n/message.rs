use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use regex::Regex;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Branching {
    pub(crate) name: String,
    pub(crate) kind: String,
    pub(crate) selectors: BTreeSet<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Analysis {
    pub(crate) placeholders: BTreeMap<String, usize>,
    pub(crate) branchings: Vec<Branching>,
    pub(crate) tags: BTreeMap<String, usize>,
    pub(crate) error: Option<String>,
}

static DOUBLE: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"\{\{\s*-?\s*([^{}\s,]+)\s*(?:,\s*[^{}]*)?\}\}"));
static BRANCHING: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"\{\s*[\w.]+\s*,\s*(?:plural|select|selectordinal)\s*,"));
static ARGUMENT: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"\{+[^{}]*\}+|%(?:\d+\$)?[-+0#]*\d*(?:\.\d+)?[a-zA-Z@]"));
static NESTING: LazyLock<Regex> = LazyLock::new(|| pattern(r"\$t\(\s*([^,)\s]+)"));
static PRINTF: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"%(?:(\d+)\$)?[-+0#]*(?:\d+|\*)?(?:\.\d+)?(?:hh|h|ll|l|L|z|j|t|q)?([sdifuxXoeEgGcp@])|%\((\w+)\)[-+0#]*\d*(?:\.\d+)?[sdifr]|%%",
    )
});
static TAG: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"<(/?)([A-Za-z0-9][\w.:-]*)((?:\s+[^<>]*?)?)\s*(/?)>"));

#[expect(
    clippy::expect_used,
    reason = "every pattern is a constant covered by tests"
)]
pub(crate) fn pattern(source: &str) -> Regex {
    Regex::new(source).expect("constant pattern")
}

pub(crate) fn analyze(text: &str) -> Analysis {
    let mut analysis = Analysis::default();
    for capture in TAG.captures_iter(if text.contains('<') { text } else { "" }) {
        let close = capture.get(1).is_some_and(|m| !m.as_str().is_empty());
        let name = capture.get(2).map_or("", |m| m.as_str());
        let selfclose = capture.get(4).is_some_and(|m| !m.as_str().is_empty());
        let token = if close {
            format!("</{name}>")
        } else if selfclose {
            format!("<{name}/>")
        } else {
            format!("<{name}>")
        };
        *analysis.tags.entry(token).or_default() += 1;
    }
    let mut positional = 0;
    for capture in PRINTF.captures_iter(if text.contains('%') { text } else { "" }) {
        let whole = capture.get(0).map_or("", |m| m.as_str());
        if whole == "%%" {
            continue;
        }
        let token = capture.get(3).map_or_else(
            || {
                let kind = normalize_printf(capture.get(2).map_or("s", |m| m.as_str()));
                let index = capture.get(1).map_or_else(
                    || {
                        positional += 1;
                        positional
                    },
                    |m| m.as_str().parse().unwrap_or(0),
                );
                format!("%{index}${kind}")
            },
            |name| format!("%({})", name.as_str()),
        );
        *analysis.placeholders.entry(token).or_default() += 1;
    }
    for capture in NESTING.captures_iter(if text.contains("$t(") { text } else { "" }) {
        let key = capture.get(1).map_or("", |m| m.as_str());
        *analysis
            .placeholders
            .entry(format!("$t({})", key.trim_matches(['"', '\''])))
            .or_default() += 1;
    }
    if text.contains("{{") && DOUBLE.is_match(text) && !BRANCHING.is_match(text) {
        for capture in DOUBLE.captures_iter(text) {
            let name = capture.get(1).map_or("", |m| m.as_str());
            *analysis
                .placeholders
                .entry(format!("{{{{{name}}}}}"))
                .or_default() += 1;
        }
        return analysis;
    }
    let chars: Vec<char> = text.chars().collect();
    let mut parser = Icu {
        chars: &chars,
        at: 0,
        analysis: &mut analysis,
    };
    if let Err(error) = parser.message(0, false) {
        parser.analysis.error = Some(error);
    }
    analysis
}

const fn normalize_printf(kind: &str) -> &str {
    match kind.as_bytes() {
        [b'i' | b'u'] => "d",
        _ => kind,
    }
}

struct Icu<'a> {
    chars: &'a [char],
    at: usize,
    analysis: &'a mut Analysis,
}

impl Icu<'_> {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.at).copied()
    }

    fn skip_ws(&mut self) {
        while self.peek().is_some_and(char::is_whitespace) {
            self.at += 1;
        }
    }

    fn message(&mut self, depth: usize, in_plural: bool) -> Result<(), String> {
        while let Some(c) = self.peek() {
            match c {
                '\'' => self.quote(in_plural),
                '{' => {
                    self.at += 1;
                    self.argument(depth)?;
                }
                '}' if depth > 0 => return Ok(()),
                '}' => return Err(format!("unmatched `}}` at character {}", self.at + 1)),
                _ => self.at += 1,
            }
        }
        if depth > 0 {
            return Err("unclosed `{` in message".to_owned());
        }
        Ok(())
    }

    fn quote(&mut self, in_plural: bool) {
        self.at += 1;
        match self.peek() {
            Some('\'') => self.at += 1,
            Some('{' | '}' | '|') => self.skip_quoted(),
            Some('#') if in_plural => self.skip_quoted(),
            _ => {}
        }
    }

    fn skip_quoted(&mut self) {
        while let Some(c) = self.peek() {
            self.at += 1;
            if c == '\'' {
                if self.peek() == Some('\'') {
                    self.at += 1;
                } else {
                    return;
                }
            }
        }
    }

    fn word(&mut self) -> String {
        let start = self.at;
        while self
            .peek()
            .is_some_and(|c| !c.is_whitespace() && !matches!(c, ',' | '{' | '}'))
        {
            self.at += 1;
        }
        self.chars
            .get(start..self.at)
            .map_or_default(|s| s.iter().collect())
    }

    fn argument(&mut self, depth: usize) -> Result<(), String> {
        self.skip_ws();
        let name = self.word();
        if name.is_empty() {
            return Err(format!("empty argument name at character {}", self.at + 1));
        }
        self.skip_ws();
        match self.peek() {
            Some('}') => {
                self.at += 1;
                self.record(format!("{{{name}}}"));
                Ok(())
            }
            Some(',') => {
                self.at += 1;
                self.skip_ws();
                let kind = self.word();
                self.skip_ws();
                match kind.as_str() {
                    "plural" | "selectordinal" | "select" => {
                        self.record(format!("{{{name}}}"));
                        self.branches(&name, &kind, depth)
                    }
                    "" => Err(format!("argument `{name}` has an empty type")),
                    _ => {
                        self.record(format!("{{{name}, {kind}}}"));
                        self.skip_style()
                    }
                }
            }
            _ => Err(format!("argument `{name}` is not closed")),
        }
    }

    fn record(&mut self, token: String) {
        *self.analysis.placeholders.entry(token).or_default() += 1;
    }

    fn skip_style(&mut self) -> Result<(), String> {
        let mut level = 0_usize;
        while let Some(c) = self.peek() {
            self.at += 1;
            match c {
                '\'' => self.skip_quoted(),
                '{' => level += 1,
                '}' if level == 0 => return Ok(()),
                '}' => level -= 1,
                _ => {}
            }
        }
        Err("unclosed argument style".to_owned())
    }

    fn branches(&mut self, name: &str, kind: &str, depth: usize) -> Result<(), String> {
        if self.peek() != Some(',') {
            return Err(format!("`{name}, {kind}` needs `,` before its branches"));
        }
        self.at += 1;
        let mut selectors = BTreeSet::new();
        loop {
            self.skip_ws();
            match self.peek() {
                Some('}') => {
                    self.at += 1;
                    break;
                }
                None => return Err(format!("`{name}, {kind}` is not closed")),
                _ => {}
            }
            let selector = self.word();
            if selector.starts_with("offset:") {
                if selector == "offset:" {
                    self.skip_ws();
                    drop(self.word());
                }
                continue;
            }
            if selector.is_empty() {
                return Err(format!("`{name}, {kind}` has a branch without a selector"));
            }
            self.skip_ws();
            if self.peek() != Some('{') {
                return Err(format!(
                    "branch `{selector}` of `{name}` needs a `{{message}}`"
                ));
            }
            self.at += 1;
            self.message(depth + 1, kind != "select")?;
            if self.peek() != Some('}') {
                return Err(format!("branch `{selector}` of `{name}` is not closed"));
            }
            self.at += 1;
            if !selectors.insert(selector.clone()) {
                return Err(format!("`{name}` repeats the `{selector}` branch"));
            }
        }
        if !selectors.contains("other") {
            return Err(format!("`{name}, {kind}` has no `other` branch"));
        }
        self.analysis.branchings.push(Branching {
            name: name.to_owned(),
            kind: kind.to_owned(),
            selectors,
        });
        Ok(())
    }
}

pub(crate) fn only_acronyms(text: &str) -> bool {
    let untagged = TAG.replace_all(text, "");
    let stripped = ARGUMENT.replace_all(&untagged, "");
    let words: Vec<&str> = stripped
        .split(|c: char| !c.is_alphabetic())
        .filter(|w| w.chars().count() > 1)
        .collect();
    words.len() < 2 || words.iter().all(|w| w.chars().all(char::is_uppercase))
}

pub(crate) fn has_letters(text: &str) -> bool {
    let stripped = TAG.replace_all(text, "");
    let stripped = DOUBLE.replace_all(&stripped, "");
    let stripped = PRINTF.replace_all(&stripped, "");
    let mut depth = 0_usize;
    stripped.chars().any(|c| {
        match c {
            '{' => depth += 1,
            '}' => depth = depth.saturating_sub(1),
            _ => {}
        }
        depth == 0 && c.is_alphabetic()
    })
}

#[cfg(test)]
mod tests {
    use super::{analyze, has_letters};

    #[test]
    fn icu_arguments_and_plural_branches() {
        let a = analyze("{count, plural, =0 {none} one {# item for {name}} other {# items}}");
        assert!(a.error.is_none(), "{a:?}");
        assert_eq!(a.placeholders.get("{count}"), Some(&1), "{a:?}");
        assert_eq!(a.placeholders.get("{name}"), Some(&1), "{a:?}");
        let b = a.branchings.first().unwrap();
        assert_eq!(b.kind, "plural", "kind");
        assert!(
            b.selectors.contains("=0") && b.selectors.contains("one"),
            "{b:?}"
        );
    }

    #[test]
    fn quoting_and_typed_arguments() {
        let a = analyze("It's '{literal}' {n, number, ::currency/EUR} at {d, date, short}");
        assert!(a.error.is_none(), "{a:?}");
        assert!(a.placeholders.contains_key("{n, number}"), "{a:?}");
        assert!(a.placeholders.contains_key("{d, date}"), "{a:?}");
        assert!(!a.placeholders.contains_key("{literal}"), "{a:?}");
    }

    #[test]
    fn errors_on_broken_syntax() {
        assert!(analyze("Hello {name").error.is_some(), "unclosed");
        assert!(analyze("{n, plural, one {x}}").error.is_some(), "no other");
        assert!(analyze("oops }").error.is_some(), "stray");
    }

    #[test]
    fn other_placeholder_syntaxes_and_tags() {
        let a = analyze("Hi {{ name }}, see $t(common.ok) <b>now</b><br/>");
        assert!(a.placeholders.contains_key("{{name}}"), "{a:?}");
        let nested =
            analyze("{n, plural, =0 {{total, number} done} other {{total, number} done, # left}}");
        assert!(
            nested.error.is_none() && nested.placeholders.contains_key("{total, number}"),
            "{nested:?}"
        );
        assert!(a.placeholders.contains_key("$t(common.ok)"), "{a:?}");
        assert_eq!(a.tags.get("<b>"), Some(&1), "{a:?}");
        assert_eq!(a.tags.get("<br/>"), Some(&1), "{a:?}");
        let p = analyze("%s has %d of %2$@ and %(name)s, 100%%");
        assert!(p.placeholders.contains_key("%1$s"), "{p:?}");
        assert!(p.placeholders.contains_key("%2$d"), "{p:?}");
        assert!(p.placeholders.contains_key("%2$@"), "{p:?}");
        assert!(p.placeholders.contains_key("%(name)"), "{p:?}");
        assert!(
            analyze("Hello %{user}").placeholders.contains_key("{user}"),
            "rails"
        );
    }

    #[test]
    fn letters_outside_placeholders() {
        assert!(has_letters("Hello {name}"), "text");
        assert!(!has_letters("{count} / {total}"), "only args");
        assert!(!has_letters("%s"), "printf");
        assert!(
            super::only_acronyms("OK") && super::only_acronyms("API / URL"),
            "acronyms"
        );
        assert!(super::only_acronyms("Dashboard"), "single word");
        assert!(!super::only_acronyms("Save changes"), "sentence");
    }
}
