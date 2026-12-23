use std::cell::RefCell;
use std::rc::Rc;
use std::sync::LazyLock;

use hashbrown::{HashMap, HashSet};
use sqruff_lib::core::config::Value;
use sqruff_lib::core::rules::context::RuleContext;
use sqruff_lib::core::rules::crawlers::Crawler;
use sqruff_lib::core::rules::{
    Erased as _, ErasedRule, LintPhase, LintResult, Rule, RuleGroups, RuleSet,
};
use sqruff_lib_core::config::ConfigOption;
use sqruff_lib_core::dialects::Dialect;
use sqruff_lib_core::dialects::init::DialectKind;
use sqruff_lib_core::dialects::syntax::{SyntaxKind, SyntaxSet};
use sqruff_lib_core::lint_fix::LintFix;
use sqruff_lib_core::parser::segments::{ErasedSegment, SegmentBuilder};

use super::indents::{after_a_gap, indented_as_if_split};
use super::lexer::{Kind, Lexer, Syntax, joins_operators};
use super::literals::Kept;
use super::names;
use super::withheld::{WordsOfStatement, can_fix, folds_names, is_called, is_join_word, withhold};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Seen(u8);

impl Seen {
    const UPPER: Self = Self(1);
    const LOWER: Self = Self(2);
    const CAPITALISED: Self = Self(4);
    const LETTERS: u8 = 8;
    pub(super) const NONE: Self = Self(0);
    pub(super) const ANY: Self = Self(7);

    fn new(word: &str) -> Self {
        let mut letters = word.chars();
        let first = letters.find(|letter| letter.is_alphabetic());
        let rest = letters.as_str();
        let mut seen = 0;
        if first.is_some() {
            seen |= Self::LETTERS;
        }
        if first.is_some_and(char::is_lowercase) {
            if !rest.contains(char::is_uppercase) {
                seen |= Self::LOWER.0;
            }
        } else {
            if !rest.contains(char::is_lowercase) {
                seen |= Self::UPPER.0;
            }
            if !rest.contains(char::is_uppercase) {
                seen |= Self::CAPITALISED.0;
            }
        }
        Self(seen)
    }

    pub(super) const fn and(self, other: Self) -> Self {
        Self(self.0 & other.0 & Self::ANY.0)
    }

    pub(super) const fn follows(self, policy: Self) -> bool {
        self.0 & Self::LETTERS == 0 || self.0 & policy.0 == policy.0
    }

    pub(super) const fn policy(self) -> Option<&'static str> {
        match self {
            Self::UPPER => Some("upper"),
            Self::LOWER => Some("lower"),
            Self::CAPITALISED => Some("capitalise"),
            _ => None,
        }
    }

    pub(super) const fn or_upper(self) -> Self {
        if self.policy().is_some() {
            self
        } else {
            Self::UPPER
        }
    }
}

#[derive(Debug, Clone, Default)]
pub(super) struct SeenCases {
    pub(super) passes: Vec<String>,
    pub(super) keywords: Vec<Seen>,
    pub(super) literals: Vec<Seen>,
}

impl SeenCases {
    pub(super) fn add(&mut self, other: &Self) {
        for (words, more) in [
            (&mut self.keywords, &other.keywords),
            (&mut self.literals, &other.literals),
        ] {
            for word in more {
                if !words.contains(word) {
                    words.push(*word);
                }
            }
        }
    }
}

pub(super) fn take_seen() -> SeenCases {
    SEEN.take()
}

const NOT_KEYWORDS: &[SyntaxKind] = &[
    SyntaxKind::DataType,
    SyntaxKind::DatetimeTypeIdentifier,
    SyntaxKind::PrimitiveType,
    SyntaxKind::NakedIdentifier,
];

fn see(code: &str, context: &RuleContext<'_>) {
    let skipped = context.parent_stack.last().is_some_and(|parent| {
        NOT_KEYWORDS.iter().any(|kind| parent.is_type(*kind))
            || (parent.is_type(SyntaxKind::FunctionName) && parent.segments().len() != 1)
    });
    if skipped || context.segment.raw().is_empty() {
        return;
    }
    let word = Seen::new(context.segment.raw());
    SEEN.with_borrow_mut(|seen| {
        let words = if code == "CP01" {
            &mut seen.keywords
        } else {
            &mut seen.literals
        };
        if !words.contains(&word) {
            words.push(word);
        }
    });
}

#[derive(Default)]
struct Recording {
    words: WordsOfStatement,
    names: NamesOfFile,
}

thread_local! {
    static SEEN: RefCell<SeenCases> = RefCell::default();
    static RECORDING: RefCell<Recording> = RefCell::default();
}

pub(super) fn forget_the_last_file() {
    drop(SEEN.take());
    drop(RECORDING.take());
}

#[derive(Default)]
struct NamesOfFile(Option<(ErasedSegment, HashSet<u32>)>);

impl NamesOfFile {
    fn keep(&mut self, code: &str, results: &mut Vec<LintResult>, context: &RuleContext<'_>) {
        if folds_names(context.dialect.name()) {
            return;
        }
        let root = context.parent_stack.first().unwrap_or(&context.segment);
        let known = match self.0.take() {
            Some(known) if known.0.addr() == root.addr() => known,
            _ => (root.clone(), names_of(root, context.dialect)),
        };
        let names = &self.0.insert(known).1;
        let changes_a_name = |result: &LintResult| {
            let mut anchors = result.fixes.iter().map(LintFix::anchor);
            anchors.any(|anchor| names.contains(&anchor.id()))
        };
        if code != "CP03" && !is_in_a_call(context) {
            return;
        }
        if code == "CP01" {
            results.retain(|result| !changes_a_name(result));
        }
        for result in results.iter_mut().filter(|result| changes_a_name(result)) {
            result.fixes.clear();
        }
    }
}

fn is_in_a_call(context: &RuleContext<'_>) -> bool {
    let mut outer = context.parent_stack.iter().rev();
    outer
        .find(|part| part.is_type(SyntaxKind::Bracketed))
        .is_some_and(|_| {
            outer
                .next()
                .is_some_and(|part| part.is_type(SyntaxKind::FunctionContents))
        })
}

fn names_of(root: &ErasedSegment, dialect: &Dialect) -> HashSet<u32> {
    let mut found = HashSet::new();
    for syntax in Syntax::readings(dialect.name(), false) {
        let names = names::of(root.raw(), dialect, syntax);
        let mut at = 0;
        for token in root.get_raw_segments() {
            if names.contains(&at) {
                _ = found.insert(token.id());
            }
            at += token.raw().len();
        }
    }
    found
}

fn keep_texts(results: &mut [LintResult], dialect: DialectKind) {
    for result in results {
        let kept = |syntax| {
            let removed = result.fixes.iter().filter_map(|fix| match fix {
                LintFix::Delete { anchor } | LintFix::Replace { anchor, .. } => {
                    Some(anchor.raw().as_str())
                }
                _ => None,
            });
            let added = result.fixes.iter().flat_map(|fix| match fix {
                LintFix::Replace { edit, .. }
                | LintFix::CreateBefore { edit, .. }
                | LintFix::CreateAfter { edit, .. } => edit.as_slice(),
                LintFix::Delete { .. } => &[],
            });
            Kept::of(removed, syntax)
                .equals(&Kept::of(added.map(|part| part.raw().as_str()), syntax))
        };
        if !Syntax::readings(dialect, false).into_iter().all(kept) {
            result.fixes.clear();
        }
    }
}

pub(super) fn only_moves_text(code: &str) -> bool {
    code.starts_with("LT") || matches!(code, "CP01" | "CP04" | "JJ01")
}

pub(super) fn explains_its_changes(code: &str) -> bool {
    !(only_moves_text(code) || code.starts_with("CP"))
}

pub(super) static RULES: LazyLock<RuleSet> = LazyLock::new(|| {
    sqruff_lib::rules::rules()
        .into_iter()
        .map(|rule| Guarded(rule).erased())
        .collect()
});

#[derive(Debug)]
struct Guarded(ErasedRule);

impl Guarded {
    fn eval_on(&self, context: &RuleContext<'_>, segment: ErasedSegment) -> Vec<LintResult> {
        let mut inner = RuleContext::new(context.tables, context.dialect, context.config, segment);
        inner.parent_stack.clone_from(&context.parent_stack);
        inner.memory = Rc::clone(&context.memory);
        self.0.eval(&inner)
    }

    fn indents(&self, context: &RuleContext<'_>) -> Vec<LintResult> {
        let judge = |file: &ErasedSegment| {
            let (file, gap) = after_a_gap(file, context.tables)
                .map_or_else(|| (file.clone(), None), |(file, gap)| (file, Some(gap)));
            let mut inner = RuleContext::new(context.tables, context.dialect, context.config, file);
            inner.templated_file.clone_from(&context.templated_file);
            let mut results = self.0.eval(&inner);
            results.retain(|result| {
                let anchors = result.fixes.iter().map(LintFix::anchor);
                !anchors
                    .chain(&result.anchor)
                    .any(|anchor| Some(anchor.id()) == gap)
            });
            results
        };
        if is_templated(context) {
            judge(&context.segment)
        } else {
            indented_as_if_split(&context.segment, context.tables, judge)
        }
    }
}

impl Rule for Guarded {
    fn load_from_config(&self, config: &HashMap<String, Value>) -> Result<ErasedRule, String> {
        Ok(Self(self.0.load_from_config(config)?).erased())
    }

    fn config_options(&self) -> Vec<ConfigOption> {
        self.0.config_options()
    }

    fn lint_phase(&self) -> LintPhase {
        self.0.lint_phase()
    }

    fn name(&self) -> &'static str {
        self.0.name()
    }

    fn config_ref(&self) -> &'static str {
        self.0.config_ref()
    }

    fn description(&self) -> &'static str {
        self.0.description()
    }

    fn long_description(&self) -> &'static str {
        self.0.long_description()
    }

    fn groups(&self) -> &'static [RuleGroups] {
        self.0.groups()
    }

    fn force_enable(&self) -> bool {
        self.0.force_enable()
    }

    fn dialect_skip(&self) -> &'static [DialectKind] {
        self.0.dialect_skip()
    }

    fn code(&self) -> &'static str {
        self.0.code()
    }

    fn is_fix_compatible(&self) -> bool {
        self.0.is_fix_compatible() && can_fix(self.code())
    }

    fn targets_templated(&self) -> bool {
        self.0.targets_templated()
    }

    fn crawl_behaviour(&self) -> Crawler {
        self.0.crawl_behaviour()
    }

    fn eval(&self, context: &RuleContext<'_>) -> Vec<LintResult> {
        if self.code() == "LT05" {
            SEEN.with_borrow_mut(|seen| {
                let text = context.segment.raw();
                if seen.passes.last().is_none_or(|last| last != text.as_str()) {
                    seen.passes.push(text.to_string());
                }
            });
        }
        let mut results = match self.code() {
            "CP01" if is_clickhouse_name(context) => Vec::new(),
            code if code.starts_with("AL") && is_join_word(&context.segment) => Vec::new(),
            "ST02"
                if context.segment.raw().contains(';')
                    || !has_a_whole_when_clause(&context.segment) =>
            {
                Vec::new()
            }
            "LT10" => self.eval_on(context, from_first_code(&context.segment)),
            "ST08" => self.eval_on(context, without_blanks_in_brackets(&context.segment)),
            "LT03" | "LT04" if starts_the_file(&context.segment) => Vec::new(),
            "ST04" if !has_a_branch(&context.segment) => Vec::new(),
            "CV05" if !has_a_right_side(context) => Vec::new(),
            "CV10" if is_not_closed(context.segment.raw()) => Vec::new(),
            "LT06" if !is_plain_call(&context.segment) => Vec::new(),
            "LT07" => misplaced_brackets(context),
            "CP05" => self.eval_on(context, only_code(&context.segment)),
            "LT02" => self.indents(context),
            "LT05" => self.eval_on(context, without_blank_start(&context.segment)),
            "LT08" => self.eval_on(context, without_main_query(&context.segment)),
            _ => self.0.eval(context),
        };
        if matches!(self.code(), "CP01" | "CP04") && !results.is_empty() {
            see(self.code(), context);
        }
        match self.code() {
            "LT05" => keep_comments_in_place(&mut results),
            "LT10" if has_a_comment_before_its_modifier(&context.segment) => {
                for result in &mut results {
                    result.fixes.clear();
                }
            }
            "LT09" if is_one_column_with_a_comment(&context.segment) => {
                for result in &mut results {
                    result.fixes.clear();
                }
            }
            "LT09" => keep_one_line_break(&mut results, context),
            "CV06" | "ST12" => keep_client_commands(&mut results, context),
            "AL09" | "ST08" if is_templated(context) => {
                for result in &mut results {
                    result.fixes.clear();
                }
            }
            _ => {}
        }
        if results.is_empty() {
            return results;
        }
        RECORDING.with_borrow_mut(|recording| {
            withhold(self.code(), &mut results, context, &mut recording.words);
            if matches!(self.code(), "CP01" | "CP03" | "CP05") {
                recording.names.keep(self.code(), &mut results, context);
            }
        });
        for result in &mut results {
            if !result.fixes.iter().all(|fix| has_a_place(fix.anchor())) {
                result.fixes.clear();
            }
        }
        let verbatim = verbatim_parts(context);
        results.retain(|result| {
            let anchors = result.fixes.iter().map(LintFix::anchor);
            !anchors
                .chain(&result.anchor)
                .any(|anchor| verbatim.contains(&anchor.id()))
        });
        if matches!(self.code(), "LT01" | "LT14") {
            let postgres = joins_operators(context.dialect.name());
            let spacing = Spacing::new(&context.segment, &results, postgres);
            results.retain(|result| !result.fixes.iter().any(|fix| spacing.changes_a_token(fix)));
        }
        if explains_its_changes(self.code()) {
            keep_operators_whole(&mut results, context);
            keep_texts(&mut results, context.dialect.name());
        }
        results
    }
}

fn is_templated(context: &RuleContext<'_>) -> bool {
    context
        .templated_file
        .as_ref()
        .is_some_and(|file| file.source_str != file.templated())
}

fn keep_one_line_break(results: &mut [LintResult], context: &RuleContext<'_>) {
    let clause = &context.segment;
    let Some(parent) = context.parent_stack.last() else {
        return;
    };
    let after = parent
        .segments()
        .iter()
        .skip_while(|part| part.id() != clause.id())
        .skip(1)
        .find(|part| !part.is_meta() && !part.is_type(SyntaxKind::Whitespace));
    let Some(line_break) = after.filter(|part| part.is_type(SyntaxKind::Newline)) else {
        return;
    };
    for result in results {
        let is_removed = |fix: &LintFix| matches!(fix, LintFix::Delete { anchor } if anchor.id() == line_break.id());
        if result.fixes.iter().any(is_removed) {
            continue;
        }
        result.fixes.retain(|fix| match fix {
            LintFix::CreateAfter { anchor, edit, .. } if anchor.id() == clause.id() => {
                edit.iter().any(ErasedSegment::is_code)
            }
            LintFix::Delete { anchor } => !anchor.is_meta(),
            _ => true,
        });
    }
}

fn keep_client_commands(results: &mut Vec<LintResult>, context: &RuleContext<'_>) {
    let has_delimiters = matches!(
        context.dialect.name(),
        DialectKind::Mysql | DialectKind::Mariadb | DialectKind::Doris | DialectKind::Starrocks
    );
    if results.is_empty() || !has_delimiters {
        return;
    }
    let root = context.parent_stack.first().unwrap_or(&context.segment);
    let sets_a_delimiter = |line: &str| {
        let word = line.split_whitespace().next();
        word.is_some_and(|word| word.eq_ignore_ascii_case("delimiter"))
    };
    if root.raw().lines().any(sets_a_delimiter) {
        results.clear();
    }
}

fn is_one_column_with_a_comment(clause: &ErasedSegment) -> bool {
    let count = |kinds: &[SyntaxKind]| {
        let parts = clause.segments().iter();
        parts
            .filter(|part| kinds.contains(&part.get_type()))
            .count()
    };
    count(&[SyntaxKind::SelectClauseElement]) == 1
        && count(&[
            SyntaxKind::Comment,
            SyntaxKind::InlineComment,
            SyntaxKind::BlockComment,
        ]) > 0
}

fn keep_operators_whole(results: &mut [LintResult], context: &RuleContext<'_>) {
    let adds_space = |fix: &LintFix| match fix {
        LintFix::CreateBefore { edit, .. } | LintFix::CreateAfter { edit, .. } => {
            edit.iter().all(ErasedSegment::is_whitespace)
        }
        _ => false,
    };
    let mut fixes = results.iter().flat_map(|result| &result.fixes);
    if !fixes.any(adds_space) {
        return;
    }
    let segment = &context.segment;
    let inner: HashSet<usize> = Syntax::readings(context.dialect.name(), false)
        .into_iter()
        .flat_map(|syntax| Lexer::new(segment.raw(), syntax))
        .filter(|token| token.kind == Kind::Symbol)
        .flat_map(|token| token.start + 1..token.start + token.text.len())
        .collect();
    let mut starts = HashSet::new();
    let mut ends = HashSet::new();
    let mut at = 0;
    for token in segment.get_raw_segments() {
        if inner.contains(&at) {
            _ = starts.insert(token.id());
        }
        at += token.raw().len();
        if inner.contains(&at) {
            _ = ends.insert(token.id());
        }
    }
    for result in results {
        result.fixes.retain(|fix| {
            let split = match fix {
                LintFix::CreateBefore { .. } => &starts,
                _ => &ends,
            };
            !(adds_space(fix) && split.contains(&fix.anchor().id()))
        });
    }
}

fn has_a_comment_before_its_modifier(clause: &ErasedSegment) -> bool {
    let mut parts = clause
        .segments()
        .iter()
        .take_while(|part| !part.is_type(SyntaxKind::SelectClauseModifier));
    parts.any(ErasedSegment::is_comment)
}

fn keep_comments_in_place(results: &mut [LintResult]) {
    for result in results {
        let moves_a_comment = result
            .fixes
            .iter()
            .any(|fix| matches!(fix, LintFix::Delete { anchor } if anchor.is_comment()));
        if moves_a_comment {
            result.fixes.clear();
        }
    }
}

fn verbatim_parts(context: &RuleContext<'_>) -> HashSet<u32> {
    let kinds = match context.dialect.name() {
        DialectKind::Databricks | DialectKind::Sparksql => {
            SyntaxSet::new(&[SyntaxKind::SetStatement, SyntaxKind::SelectHint])
        }
        DialectKind::Hive | DialectKind::Impala => SyntaxSet::single(SyntaxKind::SetStatement),
        DialectKind::Exasol => SyntaxSet::single(SyntaxKind::ScriptContent),
        _ => return HashSet::new(),
    };
    let outer = context
        .parent_stack
        .iter()
        .find(|part| kinds.contains(part.get_type()));
    outer
        .map_or_else(
            || {
                context
                    .segment
                    .recursive_crawl(&kinds, false, &SyntaxSet::EMPTY, true)
            },
            |outer| vec![outer.clone()],
        )
        .iter()
        .flat_map(|part| part.recursive_crawl_all(false))
        .map(|part| part.id())
        .collect()
}

struct Spacing {
    tokens: Vec<ErasedSegment>,
    places: HashMap<u32, usize>,
    deleted: HashSet<u32>,
    spaced_after: HashSet<u32>,
    spaced_before: HashSet<u32>,
    postgres: bool,
}

impl Spacing {
    fn new(root: &ErasedSegment, results: &[LintResult], postgres: bool) -> Self {
        let tokens: Vec<_> = root
            .get_raw_segments()
            .into_iter()
            .filter(|token| !token.is_meta())
            .collect();
        let places = tokens
            .iter()
            .enumerate()
            .map(|(place, token)| (token.id(), place))
            .collect();
        let mut spacing = Self {
            tokens,
            places,
            deleted: HashSet::new(),
            spaced_after: HashSet::new(),
            spaced_before: HashSet::new(),
            postgres,
        };
        for fix in results.iter().flat_map(|result| &result.fixes) {
            let anchors = match fix {
                LintFix::Delete { .. } => &mut spacing.deleted,
                LintFix::CreateAfter { .. } => &mut spacing.spaced_after,
                LintFix::CreateBefore { .. } => &mut spacing.spaced_before,
                LintFix::Replace { .. } => continue,
            };
            _ = anchors.insert(fix.anchor().id());
        }
        spacing
    }

    fn splits_an_operator(&self, after: usize) -> bool {
        let symbols = |token: &&ErasedSegment| {
            let raw = token.raw();
            !raw.is_empty() && raw.chars().all(|letter| POSTGRES_OPERATOR.contains(letter))
        };
        let (head, tail) = self.tokens.split_at(after);
        let mut left: Vec<_> = head.iter().rev().take_while(symbols).collect();
        left.reverse();
        let left: String = left.iter().map(|token| token.raw().as_str()).collect();
        let right = tail.iter().take_while(symbols);
        let run = right.fold(left.clone(), |run, token| run + token.raw());
        let mut start = 0;
        while start < left.len() {
            let rest = run.get(start..).unwrap_or("");
            let special = rest.contains(|letter| "~!@#%^&|?".contains(letter));
            let operator = if special {
                rest
            } else {
                rest.trim_end_matches(['+', '-'])
            };
            start += operator.len().max(1);
        }
        start > left.len()
    }

    fn changes_a_parameter(
        &self,
        left: &ErasedSegment,
        right: &ErasedSegment,
        joins: bool,
    ) -> bool {
        let colon = if joins { right } else { left };
        let Some(place) = self.places.get(&colon.id()).copied() else {
            return false;
        };
        let names = |token: &ErasedSegment| {
            let first = token.raw().chars().next();
            first.is_some_and(|first| first.is_alphabetic() || first == '_')
        };
        if colon.raw() != ":" || !self.tokens.get(place + 1).is_some_and(names) {
            return false;
        }
        if joins && matches!(left.raw().as_str(), "(" | "[") {
            return false;
        }
        if joins && (left.is_type(SyntaxKind::Keyword) || left.is_type(SyntaxKind::BinaryOperator))
        {
            return true;
        }
        let mut before = self.tokens.iter().take(place).rev();
        let last = before.find_map(|token| token.raw().chars().next_back());
        let last = if joins {
            left.raw().chars().next_back()
        } else {
            last
        };
        last.is_none_or(|last| !last.is_alphanumeric() && !"_$'\"`)]}:".contains(last))
    }

    fn changes_a_token(&self, fix: &LintFix) -> bool {
        let Some(place) = self.places.get(&fix.anchor().id()).copied() else {
            return false;
        };
        let gap = |token: &&ErasedSegment| {
            token.is_type(SyntaxKind::Whitespace) || token.is_type(SyntaxKind::Newline)
        };
        let (left, right) = match fix {
            LintFix::CreateBefore { .. } => (place.checked_sub(1), Some(place)),
            LintFix::CreateAfter { .. } => (Some(place), place.checked_add(1)),
            LintFix::Delete { .. } => {
                let (head, tail) = self.tokens.split_at(place);
                let before = head.iter().rev().take_while(gap).count();
                let after = tail.iter().take_while(gap).count();
                let start = place - before;
                let mut spaces = self.tokens.iter().skip(start).take(before + after);
                if spaces.any(|space| !self.deleted.contains(&space.id())) {
                    return false;
                }
                (start.checked_sub(1), Some(place + after))
            }
            LintFix::Replace { .. } => return false,
        };
        let near = |index: Option<usize>| index.and_then(|index| self.tokens.get(index));
        let (Some(left), Some(right)) = (near(left), near(right)) else {
            return false;
        };
        let joins = matches!(fix, LintFix::Delete { .. });
        if self.changes_a_parameter(left, right, joins) {
            return true;
        }
        if self.postgres
            && !joins
            && self
                .splits_an_operator(place + usize::from(matches!(fix, LintFix::CreateAfter { .. })))
        {
            return true;
        }
        if joins
            && (self.spaced_after.contains(&left.id()) || self.spaced_before.contains(&right.id()))
        {
            return false;
        }
        let (Some(last), Some(first)) = (left.raw().chars().last(), right.raw().chars().next())
        else {
            return false;
        };
        changes_a_word(left, last, first, joins)
            || changes_an_account(left.raw(), right.raw(), last)
            || (OPERATOR.contains(last)
                && if joins { OPERATOR } else { "=<>/|&^#" }.contains(first))
    }
}

fn changes_a_word(left: &ErasedSegment, last: char, first: char, joins: bool) -> bool {
    let in_word = |letter: char| letter.is_alphanumeric() || letter == '_';
    let keyword = left.is_type(SyntaxKind::Keyword);
    let prefix = !keyword || left.raw().chars().count() < 3;
    in_word(last)
        && (in_word(first)
            || ("'\"".contains(first) && (joins || prefix))
            || (joins && keyword && first == '.')
            || (joins && left.raw().eq_ignore_ascii_case("delimiter")))
}

fn changes_an_account(left: &str, right: &str, last: char) -> bool {
    left == "@"
        || right == "@"
        || (right.starts_with('@')
            && !right.chars().skip(1).any(|next| OPERATOR.contains(next))
            && (last.is_alphanumeric() || "_\"'`".contains(last)))
}

const POSTGRES_OPERATOR: &str = "~!@#%^&|?+-*/<>=";
const OPERATOR: &str = "~!@#%^&|?+-*/<>=:";

fn is_clickhouse_name(context: &RuleContext<'_>) -> bool {
    context.dialect.name() == DialectKind::Clickhouse
        && (super::guard::is_clickhouse_name(context.segment.raw(), is_called(context))
            || context.parent_stack.last().is_some_and(|parent| {
                parent.is_type(SyntaxKind::EngineFunction) || parent.is_type(SyntaxKind::StructType)
            }))
}

fn is_plain_call(call: &ErasedSegment) -> bool {
    [SyntaxKind::FunctionName, SyntaxKind::FunctionContents]
        .iter()
        .all(|kind| call.segments().iter().any(|part| part.is_type(*kind)))
}

fn has_a_whole_when_clause(case: &ErasedSegment) -> bool {
    let when = case
        .segments()
        .iter()
        .find(|part| part.is_type(SyntaxKind::WhenClause));
    when.is_some_and(|when| {
        let parts = when.segments().iter();
        parts
            .filter(|part| part.is_type(SyntaxKind::Expression))
            .count()
            >= 2
    })
}

fn starts_the_file(segment: &ErasedSegment) -> bool {
    segment
        .get_position_marker()
        .is_some_and(|marker| marker.templated_slice.start == 0)
}

fn has_a_branch(case: &ErasedSegment) -> bool {
    let branches = SyntaxSet::new(&[SyntaxKind::WhenClause, SyntaxKind::ElseClause]);
    let mut parts = case.segments().iter();
    parts.any(|part| branches.contains(part.get_type()))
}

fn has_a_right_side(context: &RuleContext<'_>) -> bool {
    context.parent_stack.last().is_some_and(|parent| {
        parent
            .segments()
            .iter()
            .skip_while(|part| part.id() != context.segment.id())
            .skip(1)
            .any(ErasedSegment::is_code)
    })
}

fn is_not_closed(literal: &str) -> bool {
    let text = literal.trim_start_matches(['r', 'b', 'R', 'B']);
    ["\"\"\"", "'''"].iter().any(|quotes| {
        text.strip_prefix(quotes)
            .is_some_and(|rest| !rest.ends_with(quotes))
    })
}

pub(super) fn has_a_place(segment: &ErasedSegment) -> bool {
    segment.get_position_marker().is_some_and(|marker| {
        marker.source_slice.start <= marker.source_slice.end
            && marker.templated_slice.start <= marker.templated_slice.end
    })
}

fn without_blanks_in_brackets(clause: &ErasedSegment) -> ErasedSegment {
    let parts = clause.segments();
    if clause.is_type(SyntaxKind::Bracketed) {
        let has_comment = parts.iter().any(ErasedSegment::is_comment);
        let is_blank = |part: &&ErasedSegment| {
            part.is_meta()
                || part.is_type(SyntaxKind::Whitespace)
                || (part.is_type(SyntaxKind::Newline) && !has_comment)
        };
        let inner = parts.iter().skip(1);
        let start = 1 + inner.clone().take_while(is_blank).count();
        let end = inner.rev().skip(1).take_while(is_blank).count();
        let end = parts.len().saturating_sub(1 + end);
        let kept = parts
            .iter()
            .enumerate()
            .filter(|(place, part)| !part.is_whitespace() || (start..end).contains(place));
        return clause.new(kept.map(|(_, part)| part.clone()).collect());
    }
    let leads_to_brackets = |part: &ErasedSegment| {
        [
            SyntaxKind::SelectClauseElement,
            SyntaxKind::Expression,
            SyntaxKind::Bracketed,
        ]
        .iter()
        .any(|kind| part.is_type(*kind))
    };
    if !parts.iter().any(leads_to_brackets) {
        return clause.clone();
    }
    clause.new(
        parts
            .iter()
            .map(|part| {
                if leads_to_brackets(part) {
                    without_blanks_in_brackets(part)
                } else {
                    part.clone()
                }
            })
            .collect(),
    )
}

fn without_blank_start(file: &ErasedSegment) -> ErasedSegment {
    let parts = file.segments();
    let blanks = parts
        .iter()
        .take_while(|part| part.is_whitespace() || part.is_meta())
        .count();
    parts
        .iter()
        .take(blanks)
        .rposition(|part| part.is_type(SyntaxKind::Newline))
        .and_then(|newline| parts.get(newline + 1..))
        .map_or_else(|| file.clone(), |rest| file.new(rest.to_vec()))
}

fn from_first_code(clause: &ErasedSegment) -> ErasedSegment {
    let parts = clause.segments();
    match parts.iter().position(ErasedSegment::is_code) {
        None | Some(0) => clause.clone(),
        Some(first) => clause.new(parts.iter().skip(first).cloned().collect()),
    }
}

fn without_main_query(with: &ErasedSegment) -> ErasedSegment {
    let mut parts = Vec::new();
    for part in with.segments() {
        if !part.is_type(SyntaxKind::Bracketed) {
            parts.push(part.clone());
            continue;
        }
        for inner in part.segments() {
            parts.push(inner.clone());
            if inner.is_code() {
                break;
            }
        }
    }
    with.new(parts)
}

fn only_code(segment: &ErasedSegment) -> ErasedSegment {
    let parts = segment.segments();
    if parts.iter().all(|part| !part.is_whitespace()) {
        return segment.clone();
    }
    segment.new(
        parts
            .iter()
            .filter(|part| !part.is_whitespace())
            .cloned()
            .collect(),
    )
}

fn misplaced_brackets(context: &RuleContext<'_>) -> Vec<LintResult> {
    context
        .segment
        .segments()
        .iter()
        .filter(|segment| segment.is_type(SyntaxKind::CommonTableExpression))
        .filter_map(bracket_after_code)
        .map(|bracket| {
            let newline = SegmentBuilder::newline(context.tables.next_id(), "\n");
            let fix = LintFix::create_before(bracket.clone(), vec![newline]);
            LintResult::new(Some(bracket), vec![fix], None, None)
        })
        .collect()
}

fn bracket_after_code(cte: &ErasedSegment) -> Option<ErasedSegment> {
    let body = cte
        .segments()
        .iter()
        .rfind(|segment| segment.is_type(SyntaxKind::Bracketed))?;
    let closing = body
        .segments()
        .iter()
        .find(|segment| segment.is_type(SyntaxKind::EndBracket))?;
    let raws = body.get_raw_segments();
    let ends_line = |segment: &ErasedSegment| {
        segment.is_type(SyntaxKind::Newline)
            || (segment.is_type(SyntaxKind::Placeholder) && segment.source_str() == "\n")
    };
    let before = raws
        .iter()
        .rev()
        .skip_while(|segment| *segment != closing)
        .skip(1)
        .find(|segment| {
            !matches!(
                segment.get_type(),
                SyntaxKind::Indent
                    | SyntaxKind::Implicit
                    | SyntaxKind::Dedent
                    | SyntaxKind::Whitespace
            )
        })?;
    (raws.iter().any(ends_line) && !ends_line(before)).then(|| closing.clone())
}
