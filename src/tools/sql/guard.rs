use std::collections::VecDeque;
use std::fmt;

use hashbrown::{HashMap, HashSet};
use sqruff_lib_core::dialects::Dialect;

use super::lexer::{Kind, Lexer, NESTED_TYPES, Syntax, Token};
use super::names::Names;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Case {
    Keywords,
    Calls,
    Any,
}

pub(super) struct Allowed<'a> {
    pub(super) dialect: &'a Dialect,
    pub(super) case: Case,
    pub(super) placeholders: bool,
    pub(super) keywords: Option<&'a HashSet<String>>,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Difference {
    line: usize,
    before: Option<String>,
    after: Option<String>,
}

impl Difference {
    pub(super) const fn later(mut self, lines: usize) -> Self {
        self.line += lines;
        self
    }
}

impl fmt::Display for Difference {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let line = self.line;
        match (&self.before, &self.after) {
            (Some(before), Some(after)) if before == after => {
                write!(f, "line {line}: `{before}` would move to another place")
            }
            (Some(before), Some(after)) => {
                write!(f, "line {line}: `{before}` would become `{after}`")
            }
            (Some(before), None) => write!(f, "line {line}: `{before}` would be lost"),
            (None, Some(after)) => write!(f, "line {line}: `{after}` would appear"),
            (None, None) => write!(f, "line {line}: the text would change"),
        }
    }
}

fn shown(text: &str) -> String {
    let line = text.trim().lines().next().unwrap_or_default();
    let mut short = String::new();
    for letter in line.chars().take(60) {
        if letter.is_whitespace() && letter != ' ' {
            short.extend(letter.escape_unicode());
        } else {
            short.push(letter);
        }
    }
    if line.chars().nth(60).is_some() || line.len() < text.trim().len() {
        short.push_str("...");
    }
    short
}

fn difference(source: &str, before: Option<Token<'_>>, after: Option<Token<'_>>) -> Difference {
    let place = before.map_or(source.len(), |token| token.start);
    let head = source.as_bytes().get(..place).unwrap_or_default();
    Difference {
        line: memchr::memchr_iter(b'\n', head).count() + 1,
        before: before.map(|token| shown(token.text)),
        after: after.map(|token| shown(token.text)),
    }
}

pub(super) fn merged(text: &str, token: Token<'_>) -> Difference {
    let mut found = difference(text, Some(token), None);
    found.after = found.before.take();
    found
}

fn operator<'a>(code: &str, token: &Token<'a>) -> Option<&'a str> {
    let text = token.text;
    let is_operator = token.kind == Kind::Symbol && !"()[]{},;.".contains(text);
    is_operator.then_some(match (code, text) {
        ("CV01", "!=") => "<>",
        ("ST09", ">") => "<",
        ("ST09", ">=") => "<=",
        _ => text,
    })
}

pub(super) fn keeps_operators(
    code: &str,
    before: &str,
    after: &str,
    allowed: &Allowed<'_>,
) -> Result<(), Difference> {
    let ignored = match code {
        "CV04" => "*",
        "CV11" => "::",
        _ => "",
    };
    for syntax in readings(before, allowed) {
        if let Some(token) = operator_only_in(before, after, syntax, code, ignored) {
            return Err(difference(before, Some(token), None));
        }
        if let Some(token) = operator_only_in(after, before, syntax, code, ignored) {
            return Err(merged(after, token));
        }
    }
    Ok(())
}

fn operator_only_in<'a>(
    text: &'a str,
    other: &str,
    syntax: Syntax,
    code: &str,
    ignored: &str,
) -> Option<Token<'a>> {
    let mut left: HashMap<&str, usize> = HashMap::new();
    for token in Lexer::new(other, syntax) {
        if let Some(found) = operator(code, &token) {
            *left.entry(found).or_default() += 1;
        }
    }
    Lexer::new(text, syntax).find(|token| {
        let Some(found) = operator(code, token).filter(|found| *found != ignored) else {
            return false;
        };
        match left.get_mut(found) {
            Some(count) if *count > 0 => {
                *count -= 1;
                false
            }
            _ => true,
        }
    })
}

pub(super) fn readings(text: &str, allowed: &Allowed<'_>) -> Vec<Syntax> {
    let mut readings = Syntax::readings(allowed.dialect.name(), allowed.placeholders);
    if !text.contains('\\') {
        readings.truncate(1);
    }
    if readings.len() > 1 {
        let clear: Vec<_> = readings
            .iter()
            .copied()
            .filter(|syntax| reads_clearly(text, *syntax))
            .collect();
        if clear.is_empty() {
            readings.truncate(1);
        } else {
            readings = clear;
        }
    }
    readings
}

pub(super) fn compare(before: &str, after: &str, allowed: &Allowed<'_>) -> Result<(), Difference> {
    let keywords = Keywords::new(allowed.dialect);
    readings(before, allowed)
        .into_iter()
        .try_for_each(|syntax| compare_reading(before, after, syntax, allowed, &keywords))
}

pub(super) fn keeps_line_ends(
    before: &str,
    after: &str,
    allowed: &Allowed<'_>,
) -> Result<(), Difference> {
    if !before.contains('\r') {
        return Ok(());
    }
    let ends = |text| {
        let mut ends = Vec::new();
        for syntax in readings(text, allowed) {
            for token in Lexer::new(text, syntax).filter(|token| token.kind != Kind::Comment) {
                let parts = token.text.split('\n').rev().skip(1);
                ends.extend(parts.map(|line| line.ends_with('\r')));
            }
        }
        ends
    };
    if ends(before) == ends(after) {
        Ok(())
    } else {
        Err(difference(before, None, None))
    }
}

fn reads_clearly(text: &str, syntax: Syntax) -> bool {
    Lexer::new(text, syntax).all(|token| {
        let next = text
            .get(token.start + token.text.len()..)
            .and_then(|rest| rest.chars().next());
        let glued = token.kind == Kind::Quoted
            && token.text.ends_with('\'')
            && next.is_some_and(char::is_alphanumeric);
        token.complete && !glued
    })
}

const KEYWORD_SETS: &[&str] = &[
    "reserved_keywords",
    "unreserved_keywords",
    "future_reserved_keywords",
    "datetime_units",
    "extended_datetime_units",
    "date_part_function_name",
    "bare_functions",
];

const KEYWORDS: &[&str] = &[
    "TRUE",
    "FALSE",
    "NULL",
    "UNKNOWN",
    "MERGE",
    "USING",
    "OUTPUT",
    "RETURN",
    "RETURNS",
    "MODIFY",
    "VALUE",
    "WINDOW",
    "WITHIN",
    "PARTITION",
    "MONTH",
    "YEAR",
    "DAY",
    "WEEK",
    "HOUR",
    "MINUTE",
    "MINUTES",
    "SECOND",
    "MILLENNIUM",
    "WK",
    "RUN",
    "CURRENT_DATE",
    "CURRENT_DATETIME",
    "CURRENT_TIME",
    "CURRENT_TIMESTAMP",
    "CURRENT_USER",
    "SESSION_USER",
];

const SEQUENCE_KEYWORDS: &[&str] = &["nextval", "currval"];

struct Keywords(Vec<HashSet<&'static str>>);

impl Keywords {
    fn new(dialect: &Dialect) -> Self {
        Self(KEYWORD_SETS.iter().map(|name| dialect.sets(name)).collect())
    }

    fn contain(&self, word: &str) -> bool {
        let word = word.to_uppercase();
        self.0.iter().any(|set| set.contains(word.as_str())) || KEYWORDS.contains(&word.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Gap {
    None,
    Space,
    Line,
}

#[derive(Clone)]
struct Step<'a> {
    token: Token<'a>,
    gap: Gap,
    after_string: bool,
    called: bool,
    comments: Vec<Token<'a>>,
}

struct Side<'a> {
    text: &'a str,
    lexer: Lexer<'a>,
    end: usize,
    string: bool,
    comments: Vec<Token<'a>>,
    owed: VecDeque<Token<'a>>,
}

impl<'a> Side<'a> {
    const fn new(text: &'a str, syntax: Syntax) -> Self {
        Self {
            text,
            lexer: Lexer::new(text, syntax),
            end: 0,
            string: false,
            comments: Vec::new(),
            owed: VecDeque::new(),
        }
    }

    fn next(&mut self) -> Option<Step<'a>> {
        let mut gap = Gap::None;
        loop {
            let token = self.lexer.next();
            let start = token.map_or(self.text.len(), |token| token.start);
            let space = self.text.get(self.end..start).unwrap_or("");
            if space.contains(['\n', '\r']) {
                gap = Gap::Line;
            } else if gap == Gap::None && !space.is_empty() {
                gap = Gap::Space;
            }
            let token = token?;
            self.end = token.start + token.text.len();
            if token.kind == Kind::Comment {
                self.comments.push(token);
                if gap == Gap::None {
                    gap = Gap::Space;
                }
                continue;
            }
            let quoted = token.kind == Kind::Quoted;
            let step = Step {
                token,
                gap,
                after_string: self.string && quoted && token.text.starts_with('\''),
                called: self.text.get(self.end..).is_some_and(is_before_a_bracket),
                comments: std::mem::take(&mut self.comments),
            };
            self.string = quoted && token.text.ends_with('\'');
            return Some(step);
        }
    }
}

fn is_before_a_bracket(rest: &str) -> bool {
    let mut rest = rest.trim_start();
    loop {
        let after = if let Some(line) = rest.strip_prefix("--") {
            line.split_once('\n')
        } else if let Some(block) = rest.strip_prefix("/*") {
            block.split_once("*/")
        } else {
            return rest.starts_with('(');
        };
        let Some((_, after)) = after else {
            return false;
        };
        rest = after.trim_start();
    }
}

const CALLS: &[&str] = &[
    "adddate",
    "bit_and",
    "bit_or",
    "bit_xor",
    "cast",
    "count",
    "curdate",
    "curtime",
    "date_add",
    "date_sub",
    "extract",
    "group_concat",
    "max",
    "mid",
    "min",
    "now",
    "position",
    "session_user",
    "std",
    "stddev",
    "stddev_pop",
    "stddev_samp",
    "subdate",
    "substr",
    "substring",
    "sum",
    "sysdate",
    "system_user",
    "trim",
    "var_pop",
    "var_samp",
    "variance",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Before {
    Table,
    CallOrTable,
    Call,
    Other,
}

impl Before {
    fn next(self, word: &Token<'_>, syntax: Syntax) -> Self {
        let among = |names: &[&str]| {
            word.kind == Kind::Word
                && names
                    .iter()
                    .any(|name| word.text.eq_ignore_ascii_case(name))
        };
        if !syntax.calls_need_brackets() {
            Self::Other
        } else if among(CALLS) {
            if self == Self::Table {
                Self::CallOrTable
            } else {
                Self::Call
            }
        } else if among(&["table", "exists", "into", "references", "view"]) {
            Self::Table
        } else {
            Self::Other
        }
    }
}

fn keeps_its_place(left: &Step<'_>, right: &Step<'_>, before: Before) -> bool {
    let joins_strings = left.after_string
        && right.after_string
        && (left.gap == Gap::Line) != (right.gap == Gap::Line);
    let glued = (left.gap == Gap::None, right.gap == Gap::None);
    let moves_bracket = left.token.text == "("
        && match before {
            Before::Call => glued == (true, false),
            Before::CallOrTable => glued.0 != glued.1,
            Before::Table | Before::Other => false,
        };
    !joins_strings && !moves_bracket
}

fn compare_reading(
    before: &str,
    after: &str,
    syntax: Syntax,
    allowed: &Allowed<'_>,
    keywords: &Keywords,
) -> Result<(), Difference> {
    let mut old = Side::new(before, syntax);
    let mut new = Side::new(after, syntax);
    let mut place = Before::Other;
    let mut names = Names::new(allowed.dialect);
    let mut changed = None;
    loop {
        let (left, right) = (old.next(), new.next());
        if let Some(name) = names.follow(left.as_ref().map(|step| step.token))
            && let Some(other) = changed.take()
            && allowed
                .keywords
                .is_some_and(|known| !known.contains(&name.text.to_lowercase()))
        {
            return Err(difference(before, Some(name), Some(other)));
        }
        let (left, right) = match (left, right) {
            (None, None) => {
                let (last, end) = (
                    std::mem::take(&mut old.comments),
                    std::mem::take(&mut new.comments),
                );
                return same_comments(&mut old, last, &mut new, end, None);
            }
            (Some(left), Some(right))
                if same_token(&left, &right, allowed, keywords, syntax)
                    && keeps_its_place(&left, &right, place) =>
            {
                (left, right)
            }
            (left, right) => {
                return Err(difference(
                    before,
                    left.map(|step| step.token),
                    right.map(|step| step.token),
                ));
            }
        };
        changed = (left.token.text != right.token.text).then_some(right.token);
        place = place.next(&left.token, syntax);
        same_comments(
            &mut old,
            left.comments,
            &mut new,
            right.comments,
            Some(&left.token),
        )?;
    }
}

pub(super) const TYPES: &[&str] = &[
    "bigint",
    "bignumeric",
    "binary",
    "blob",
    "bool",
    "boolean",
    "bytes",
    "char",
    "clob",
    "date",
    "datetime",
    "decimal",
    "double",
    "float",
    "float64",
    "int",
    "int64",
    "integer",
    "json",
    "jsonb",
    "longtext",
    "number",
    "numeric",
    "nvarchar",
    "real",
    "serial",
    "smallint",
    "string",
    "text",
    "time",
    "timestamp",
    "timestamptz",
    "tinyint",
    "uuid",
    "varbinary",
    "varchar",
    "varchar2",
    "variant",
];

const CLICKHOUSE_KEYWORDS_BEFORE_BRACKETS: &[&str] = &[
    "all",
    "and",
    "as",
    "between",
    "by",
    "cast",
    "columns",
    "distinct",
    "else",
    "except",
    "exists",
    "extract",
    "from",
    "having",
    "in",
    "intersect",
    "interval",
    "into",
    "join",
    "key",
    "like",
    "not",
    "on",
    "or",
    "over",
    "partition",
    "primary",
    "replace",
    "select",
    "settings",
    "table",
    "then",
    "ttl",
    "union",
    "using",
    "values",
    "when",
    "where",
    "with",
];

pub(super) fn is_clickhouse_name(word: &str, called: bool) -> bool {
    let among = |names: &[&str]| names.iter().any(|name| word.eq_ignore_ascii_case(name));
    (among(NESTED_TYPES) && !among(&["table"]))
        || (!called && among(TYPES) && !among(&["date", "time", "timestamp"]))
        || (called && !among(CLICKHOUSE_KEYWORDS_BEFORE_BRACKETS))
}

fn may_change_case(
    left: &Step<'_>,
    allowed: &Allowed<'_>,
    keywords: &Keywords,
    syntax: Syntax,
) -> bool {
    let word = left.token.text;
    let among = |names: &[&str]| names.iter().any(|name| word.eq_ignore_ascii_case(name));
    if allowed.case == Case::Any {
        return true;
    }
    if left.token.member {
        return among(SEQUENCE_KEYWORDS);
    }
    if syntax.clickhouse() && is_clickhouse_name(word, left.called) {
        return false;
    }
    keywords.contain(word) || (allowed.case == Case::Calls && (left.called || among(TYPES)))
}

fn string_prefix(text: &str) -> &str {
    text.split_once('\'').map_or("", |(prefix, _)| prefix)
}

fn same_token(
    left_step: &Step<'_>,
    right: &Step<'_>,
    allowed: &Allowed<'_>,
    keywords: &Keywords,
    syntax: Syntax,
) -> bool {
    let (left, right) = (&left_step.token, &right.token);
    if left.kind != right.kind {
        return false;
    }
    if left.text == right.text {
        return true;
    }
    let same_letters = || left.text.eq_ignore_ascii_case(right.text);
    match left.kind {
        Kind::Word => {
            left.text.eq_ignore_ascii_case(right.text)
                && may_change_case(left_step, allowed, keywords, syntax)
        }
        Kind::Raw => {
            let word = left.text.split_whitespace().next().unwrap_or("");
            word.eq_ignore_ascii_case("go") && same_letters()
        }
        Kind::Quoted if left.text.starts_with(':') => {
            [":new", ":old"]
                .iter()
                .any(|name| left.text.eq_ignore_ascii_case(name))
                && same_letters()
        }
        Kind::Quoted if left.text.starts_with('&') => allowed.case == Case::Any && same_letters(),
        Kind::Quoted => {
            let (old, new) = (string_prefix(left.text), string_prefix(right.text));
            let tagged = |open: &&str| left.text.contains(*open);
            (!old.is_empty()
                && old.bytes().all(|byte| byte.is_ascii_alphanumeric())
                && old.eq_ignore_ascii_case(new)
                && left.text.get(old.len()..) == right.text.get(new.len()..))
                || (["{{", "{%", "{#"].iter().any(tagged)
                    && without_tag_padding(left.text) == without_tag_padding(right.text))
        }
        _ => false,
    }
}

fn without_tag_padding(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = ["{{", "{%", "{#"]
        .iter()
        .filter_map(|open| rest.find(open))
        .min()
    {
        let (head, tag) = rest.split_at(open + 2);
        let close = ["}}", "%}", "#}"]
            .iter()
            .filter_map(|close| tag.find(close))
            .min()
            .unwrap_or(tag.len());
        let (body, tail) = tag.split_at(close);
        let signs = ['-', '+'];
        out.push_str(head);
        if body.starts_with(signs) {
            out.push('\u{1}');
        }
        out.push_str(body.trim());
        if body.ends_with(signs) {
            out.push('\u{1}');
        }
        rest = tail;
    }
    out.push_str(rest);
    out
}

fn lines<'a>(comment: &Token<'a>) -> impl Iterator<Item = &'a str> + use<'a> {
    comment
        .text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
}

fn is_separator(token: &Token<'_>) -> bool {
    match token.kind {
        Kind::Symbol => !matches!(token.text, "(" | ")" | "[" | "]" | "{" | "}" | ";" | "."),
        Kind::Word => ["and", "or"]
            .iter()
            .any(|word| token.text.eq_ignore_ascii_case(word)),
        _ => false,
    }
}

fn same_comments<'a>(
    old: &mut Side<'a>,
    before: Vec<Token<'a>>,
    new: &mut Side<'a>,
    after: Vec<Token<'a>>,
    next: Option<&Token<'a>>,
) -> Result<(), Difference> {
    if before.is_empty() && after.is_empty() && old.owed.is_empty() && new.owed.is_empty() {
        return Ok(());
    }
    let equal = |left: &Token<'_>, right: &Token<'_>| {
        left.text == right.text || lines(left).eq(lines(right))
    };
    let owed = (old.owed.len(), new.owed.len());
    old.owed.extend(before);
    new.owed.extend(after);
    let mut matched = 0;
    while let (Some(left), Some(right)) = (old.owed.front(), new.owed.front()) {
        if !equal(left, right) {
            break;
        }
        matched += 1;
        _ = old.owed.pop_front();
        _ = new.owed.pop_front();
    }
    let settled = matched >= owed.0 && matched >= owed.1;
    let left_over = old.owed.is_empty() && new.owed.is_empty();
    let one_side = old.owed.is_empty() || new.owed.is_empty();
    if settled && (left_over || (one_side && next.is_some_and(is_separator))) {
        return Ok(());
    }
    let (lost, found) = (old.owed.front().copied(), new.owed.front().copied());
    let elsewhere = |text: &str, comment: Token<'_>| text.contains(comment.text.trim());
    Err(match (lost, found) {
        (Some(lost), _) => {
            let moved = elsewhere(new.text, lost).then_some(lost);
            difference(old.text, Some(lost), moved)
        }
        (None, Some(found)) => {
            let place = next.copied().filter(|_| !elsewhere(old.text, found));
            let mut result = difference(old.text, place.or_else(|| next.copied()), Some(found));
            result.before = elsewhere(old.text, found).then(|| shown(found.text));
            result
        }
        (None, None) => difference(old.text, next.copied(), None),
    })
}

#[cfg(test)]
mod tests;
