use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Severity {
    Off,
    #[serde(alias = "warning")]
    Warn,
    Error,
}

impl JsonSchema for Severity {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "Severity".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "type": "string",
            "enum": ["off", "warn", "warning", "error"]
        })
    }
}

impl Severity {
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Warn => "warning",
            Self::Error => "error",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Fix {
    pub(crate) start: usize,
    pub(crate) end: usize,
    pub(crate) replacement: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Finding {
    pub(crate) start: usize,
    pub(crate) end: usize,
    pub(crate) message: String,
    pub(crate) fix: Option<Fix>,
}

impl Finding {
    pub(crate) fn new(start: usize, end: usize, message: impl Into<String>) -> Self {
        Self {
            start,
            end,
            message: message.into(),
            fix: None,
        }
    }

    pub(crate) fn with_fix(mut self, replacement: impl Into<String>) -> Self {
        self.fix = Some(Fix {
            start: self.start,
            end: self.end,
            replacement: replacement.into(),
        });
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Diagnostic {
    pub(crate) rule: String,
    pub(crate) severity: Severity,
    pub(crate) path: String,
    pub(crate) line: usize,
    pub(crate) column: usize,
    pub(crate) end_line: usize,
    pub(crate) end_column: usize,
    pub(crate) message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) source: Option<String>,
    #[serde(default)]
    pub(crate) fixable: bool,
}

impl Diagnostic {
    fn engine(&self) -> &str {
        self.rule.split_once('/').map_or("", |(engine, _)| engine)
    }

    fn order_key(&self) -> impl Ord + '_ {
        (
            (&self.path, self.line, self.column),
            (self.engine(), &self.rule, std::cmp::Reverse(self.severity)),
            (&self.message, self.end_line, self.end_column),
            (&self.source, self.fixable),
        )
    }
}

impl Ord for Diagnostic {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.order_key().cmp(&other.order_key())
    }
}

impl PartialOrd for Diagnostic {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

#[derive(Debug)]
pub(crate) struct LineIndex {
    starts: Vec<usize>,
}

impl LineIndex {
    #[expect(clippy::integer_division, reason = "rough capacity estimate")]
    pub(crate) fn new(text: &str) -> Self {
        let mut starts = Vec::with_capacity(text.len() / 32 + 1);
        starts.push(0);
        starts.extend(memchr::memchr_iter(b'\n', text.as_bytes()).map(|at| at + 1));
        Self { starts }
    }

    pub(crate) fn line_of(&self, offset: usize) -> usize {
        match self.starts.binary_search(&offset) {
            Ok(index) => index,
            Err(index) => index.saturating_sub(1),
        }
    }

    pub(crate) fn position(&self, text: &str, offset: usize) -> (usize, usize) {
        let line = self.line_of(offset);
        let start = self.starts.get(line).copied().unwrap_or(0);
        let column = text
            .get(start..offset)
            .map_or(1, |prefix| prefix.chars().count() + 1);
        (line + 1, column)
    }

    pub(crate) const fn positions<'text>(&'text self, text: &'text str) -> Positions<'text> {
        Positions {
            index: self,
            text,
            offset: 0,
            line: 0,
            column: 1,
        }
    }

    pub(crate) fn line_text<'text>(&self, text: &'text str, line: usize) -> &'text str {
        let start = self
            .starts
            .get(line.saturating_sub(1))
            .copied()
            .unwrap_or(0);
        let end = self
            .starts
            .get(line)
            .map_or(text.len(), |next| next.saturating_sub(1));
        text.get(start..end).unwrap_or("").trim_end_matches('\r')
    }
}

pub(crate) struct Positions<'text> {
    index: &'text LineIndex,
    text: &'text str,
    offset: usize,
    line: usize,
    column: usize,
}

impl Positions<'_> {
    pub(crate) fn at(&mut self, offset: usize) -> (usize, usize) {
        let line = self.index.line_of(offset);
        if line != self.line || offset < self.offset {
            self.offset = self.index.starts.get(line).copied().unwrap_or(0);
            self.line = line;
            self.column = 1;
        }
        let Some(passed) = self.text.get(self.offset..offset) else {
            return (line + 1, 1);
        };
        self.column += passed.chars().count();
        self.offset = offset;
        (line + 1, self.column)
    }
}

#[cfg(test)]
mod tests {
    use super::{Diagnostic, LineIndex, Severity};

    fn at_one_place(rule: &str, severity: Severity, message: &str) -> Diagnostic {
        Diagnostic {
            rule: rule.to_owned(),
            severity,
            path: "src/a.ts".to_owned(),
            line: 3,
            column: 7,
            end_line: 3,
            end_column: 9,
            message: message.to_owned(),
            source: None,
            fixable: false,
        }
    }

    fn permutations(items: &[Diagnostic]) -> Vec<Vec<Diagnostic>> {
        if items.len() <= 1 {
            return vec![items.to_vec()];
        }
        let mut all = Vec::new();
        for index in 0..items.len() {
            let mut rest = items.to_vec();
            let first = rest.remove(index);
            for mut tail in permutations(&rest) {
                tail.insert(0, first.clone());
                all.push(tail);
            }
        }
        all
    }

    #[test]
    fn ties_at_one_position_sort_by_engine_rule_severity_then_message() {
        let expected = vec![
            at_one_place("conflict-markers", Severity::Error, "marker"),
            at_one_place("oxlint/eslint/no-var", Severity::Warn, "var"),
            at_one_place("oxlint/oxlint", Severity::Error, "Failed to open b.ts"),
            at_one_place("oxlint/oxlint", Severity::Warn, "Failed to open a.ts"),
            at_one_place("oxlint/oxlint", Severity::Warn, "Failed to open c.ts"),
            at_one_place("ruff/F401", Severity::Error, "unused"),
            at_one_place("ruff/F811", Severity::Error, "redefined"),
        ];
        for tail in permutations(&expected[2..]) {
            let mut order: Vec<Diagnostic> =
                expected[..2].iter().rev().cloned().chain(tail).collect();
            order.sort();
            assert_eq!(order, expected);
        }
    }

    #[test]
    fn positions_are_one_based() {
        let text = "ab\ncd\n";
        let index = LineIndex::new(text);
        assert_eq!(index.position(text, 0), (1, 1), "start");
        assert_eq!(index.position(text, 4), (2, 2), "second line");
        assert_eq!(index.line_text(text, 2), "cd", "line text");
    }

    #[test]
    fn positions_in_any_order_equal_single_positions() {
        let text = "ab\u{e9}cd\u{4e2d}ef\n\ngh\r\nij";
        let index = LineIndex::new(text);
        let mut positions = index.positions(text);
        let forwards = 0..=text.len();
        for offset in forwards.clone().chain(forwards.rev()).chain([3, 9, 5, 4]) {
            assert_eq!(
                positions.at(offset),
                index.position(text, offset),
                "{offset}"
            );
        }
    }
}
