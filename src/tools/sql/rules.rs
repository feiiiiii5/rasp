use std::cell::RefCell;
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

use super::lexer::{Kind, Lexer, Syntax, joins_operators};
use super::literals::Kept;
use super::names;
use super::trail::Trail;
use super::withheld::{WordsOfStatement, folds_names, is_called, is_join_word, withhold};

#[derive(Default)]
struct Recording {
    trail: Option<Trail>,
    words: WordsOfStatement,
    names: NamesOfFile,
}

thread_local! {
    static RECORDING: RefCell<Recording> = RefCell::default();
}

pub(super) fn start_recording(trail: Option<Trail>) {
    RECORDING.set(Recording {
        trail,
        ..Recording::default()
    });
}

pub(super) fn take_recorded() -> Option<Trail> {
    RECORDING.take().trail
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

pub(super) static RULES: LazyLock<RuleSet> = LazyLock::new(|| {
    sqruff_lib::rules::rules()
        .into_iter()
        .map(|rule| Guarded(rule).erased())
        .collect()
});

#[derive(Debug)]
struct Guarded(ErasedRule);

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
        self.0.is_fix_compatible()
    }

    fn targets_templated(&self) -> bool {
        self.0.targets_templated()
    }

    fn crawl_behaviour(&self) -> Crawler {
        self.0.crawl_behaviour()
    }

    fn eval(&self, context: &RuleContext<'_>) -> Vec<LintResult> {
        RECORDING.with_borrow_mut(|recording| {
            if let Some(trail) = &mut recording.trail {
                trail.arrive(self.code(), context);
            }
        });
        let mut results = match self.code() {
            "CP01" if is_clickhouse_name(context) => Vec::new(),
            code if code.starts_with("AL") && is_join_word(&context.segment) => Vec::new(),
            "ST02" if context.segment.raw().contains(';') => Vec::new(),
            "LT06" if !is_plain_call(&context.segment) => Vec::new(),
            "LT07" => misplaced_brackets(context),
            "LT08" => self.0.eval(&RuleContext::new(
                context.tables,
                context.dialect,
                context.config,
                without_main_query(&context.segment),
            )),
            _ => self.0.eval(context),
        };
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
            "CV06" | "ST12" => keep_client_commands(&mut results, context),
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
        if self.code().starts_with("CP") {
            RECORDING.with_borrow_mut(|recording| {
                if let Some(trail) = &mut recording.trail {
                    trail.read_as_keywords(&results);
                }
            });
        } else if !only_moves_text(self.code()) {
            keep_operators_whole(&mut results, context);
            keep_texts(&mut results, context.dialect.name());
            RECORDING.with_borrow_mut(|recording| {
                if let Some(trail) = &mut recording.trail {
                    trail.record(&self.0, context, &results);
                }
            });
        }
        results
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

fn without_main_query(with: &ErasedSegment) -> ErasedSegment {
    let parts = with
        .segments()
        .iter()
        .map(|part| match part.segments() {
            [bracket, ..] if part.is_type(SyntaxKind::Bracketed) => bracket.clone(),
            _ => part.clone(),
        })
        .collect();
    with.new(parts)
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
