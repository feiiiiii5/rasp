use std::borrow::Cow;

use hashbrown::{HashMap, HashSet};
use sqruff_lib::core::config::FluffConfig;
use sqruff_lib::core::rules::context::RuleContext;
use sqruff_lib::core::rules::noqa::IgnoreMask;
use sqruff_lib::core::rules::{ErasedRule, LintResult};
use sqruff_lib_core::dialects::Dialect;
use sqruff_lib_core::dialects::syntax::SyntaxKind;
use sqruff_lib_core::lint_fix::LintFix;
use sqruff_lib_core::linter::compute_anchor_edit_info;
use sqruff_lib_core::parser::segments::ErasedSegment;
use sqruff_lib_core::segments::AnchorEditInfo;

use super::guard::{self, Allowed, Case, Difference};
use super::lexer::Lexer;

type Fixes = HashMap<u32, AnchorEditInfo>;
pub(super) type RuleNames = HashMap<&'static str, HashSet<&'static str>>;

struct Round {
    code: &'static str,
    root: ErasedSegment,
    fixes: Fixes,
}

pub(super) struct Trail {
    source: String,
    case: Case,
    placeholders: bool,
    rules: Option<RuleNames>,
    expected: Option<String>,
    first: Option<ErasedSegment>,
    mask: Option<IgnoreMask>,
    round: Option<Round>,
    refused: Option<Difference>,
    keywords: HashSet<String>,
}

impl Trail {
    pub(super) fn new(
        source: &str,
        case: Case,
        placeholders: bool,
        rules: Option<RuleNames>,
    ) -> Self {
        Self {
            source: source.to_owned(),
            case,
            placeholders,
            rules,
            expected: None,
            first: None,
            mask: None,
            round: None,
            refused: None,
            keywords: HashSet::new(),
        }
    }

    const fn allowed<'a>(&'a self, dialect: &'a Dialect) -> Allowed<'a> {
        Allowed {
            dialect,
            case: self.case,
            placeholders: self.placeholders,
            keywords: Some(&self.keywords),
        }
    }

    pub(super) fn read_as_keywords(&mut self, results: &[LintResult]) {
        for fix in results.iter().flat_map(|result| &result.fixes) {
            let word = fix.anchor().raw().to_lowercase();
            _ = self.keywords.insert(word);
        }
    }

    pub(super) fn arrive(&mut self, code: &str, context: &RuleContext<'_>) {
        let root = context.parent_stack.first().unwrap_or(&context.segment);
        if self.first.is_none() {
            self.first = Some(root.clone());
        }
        let Some(round) = &self.round else {
            return;
        };
        if round.root.addr() == root.addr() {
            if round.code != code {
                self.round = None;
            }
            return;
        }
        if let Some(round) = self.round.take()
            && self.refused.is_none()
            && let Err(difference) = self.settle(round, root, context.dialect)
        {
            self.refused = Some(difference);
        }
    }

    pub(super) fn record(
        &mut self,
        rule: &ErasedRule,
        context: &RuleContext<'_>,
        results: &[LintResult],
    ) {
        for result in results {
            if result.fixes.is_empty() || self.is_dropped(rule, context, result) {
                continue;
            }
            let round = self.round.get_or_insert_with(|| Round {
                code: rule.code(),
                root: context
                    .parent_stack
                    .first()
                    .unwrap_or(&context.segment)
                    .clone(),
                fixes: Fixes::default(),
            });
            compute_anchor_edit_info(&mut round.fixes, result.fixes.clone());
        }
    }

    fn is_dropped(
        &mut self,
        rule: &ErasedRule,
        context: &RuleContext<'_>,
        result: &LintResult,
    ) -> bool {
        let conflict = context.templated_file.as_ref().is_some_and(|file| {
            let mut fixes = result.fixes.iter();
            fixes.any(|fix| fix.has_template_conflicts(file))
        });
        if conflict {
            return true;
        }
        if self.mask.is_none()
            && let (Some(rules), Some(first)) = (&self.rules, &self.first)
        {
            self.mask = Some(IgnoreMask::from_tree(first, rules).0);
        }
        self.mask
            .as_ref()
            .is_some_and(|mask| mask.is_masked(result, Some(rule), false))
    }

    fn known(&self) -> Cow<'_, str> {
        self.expected
            .as_deref()
            .map_or_else(|| unix(&self.source), Cow::Borrowed)
    }

    fn follow(&self, root: &ErasedSegment, dialect: &Dialect) -> Result<(), Difference> {
        guard::compare(&self.known(), &source_of(root), &self.allowed(dialect))
    }

    fn settle(
        &mut self,
        round: Round,
        after: &ErasedSegment,
        dialect: &Dialect,
    ) -> Result<(), Difference> {
        let allowed = self.allowed(dialect);
        self.follow(&round.root, dialect)?;
        let expected = Expected::new(round, &allowed)?;
        guard::compare(&expected.text, &source_of(after), &allowed)?;
        self.expected = Some(expected.text);
        Ok(())
    }

    pub(super) fn finish(mut self, fixed: &str, dialect: &Dialect) -> Result<(), Difference> {
        if let Some(refused) = self.refused {
            return Err(refused);
        }
        let round = self.round.take();
        let allowed = self.allowed(dialect);
        if round.is_none() && self.expected.is_none() {
            return guard::compare(&self.source, fixed, &allowed);
        }
        guard::keeps_line_ends(&self.source, fixed, &allowed)?;
        let fixed = unix(fixed);
        let Some(round) = round else {
            return guard::compare(&self.known(), &fixed, &allowed);
        };
        self.follow(&round.root, dialect)?;
        let applied = Expected::new(round, &allowed)
            .and_then(|expected| guard::compare(&expected.text, &fixed, &allowed));
        applied.or_else(|difference| {
            guard::compare(&self.known(), &fixed, &allowed).map_err(|_| difference)
        })
    }
}

fn unix(text: &str) -> Cow<'_, str> {
    if text.contains("\r\n") {
        Cow::Owned(text.replace("\r\n", "\n"))
    } else {
        Cow::Borrowed(text)
    }
}

pub(super) fn known_rules(config: &FluffConfig, names: &RuleNames) -> Option<RuleNames> {
    let flag = |key| config.get(key, "core").as_bool().unwrap_or(false);
    let except = config
        .get("disable_noqa_except", "core")
        .as_string()
        .filter(|value| !value.is_empty());
    (!flag("disable_noqa") || except.is_some())
        .then(|| sqruff_lib::core::linter::core::Linter::allowed_rule_ref_map(names, except))
}

fn source_of(root: &ErasedSegment) -> Cow<'_, str> {
    let is_plain = root
        .get_position_marker()
        .is_none_or(|marker| marker.templated_file.source_str == marker.templated_file.templated());
    let tokens = root.get_raw_segments();
    let mut after_comment = false;
    let runs_on = |token: &ErasedSegment| {
        let glued = after_comment && !token.raw().is_empty() && !ends_a_line(token);
        after_comment =
            token.is_type(SyntaxKind::InlineComment) || (after_comment && token.raw().is_empty());
        glued
    };
    if is_plain && !tokens.iter().any(runs_on) {
        return Cow::Borrowed(root.raw());
    }
    let mut view = View::default();
    for token in &tokens {
        view.push(token);
    }
    Cow::Owned(view.text)
}

fn ends_a_line(token: &ErasedSegment) -> bool {
    token.raw().starts_with(['\n', '\r'])
}

fn is_filled_in(token: &ErasedSegment) -> bool {
    token.get_position_marker().is_some_and(|marker| {
        let shown = marker
            .templated_file
            .templated()
            .get(marker.templated_slice.clone());
        shown == Some(token.raw().as_str()) && marker.source_str() != token.raw()
    })
}

#[derive(Default)]
struct View {
    text: String,
    filled_in: Option<std::ops::Range<usize>>,
    after_comment: bool,
}

impl View {
    fn start(&mut self, token: &ErasedSegment) {
        if token.raw().is_empty() {
            return;
        }
        if self.after_comment && !ends_a_line(token) {
            self.text.push('\n');
        }
        self.after_comment = token.is_type(SyntaxKind::InlineComment);
    }

    fn push(&mut self, token: &ErasedSegment) {
        self.start(token);
        self.write(token);
    }

    fn write(&mut self, token: &ErasedSegment) {
        if !is_filled_in(token) {
            self.filled_in = None;
            self.text.push_str(token.raw());
            return;
        }
        if let Some(marker) = token.get_position_marker()
            && self.filled_in.as_ref() != Some(&marker.source_slice)
        {
            self.filled_in = Some(marker.source_slice.clone());
            self.text.push_str(marker.source_str());
        }
    }
}

struct Expected {
    text: String,
    joints: Vec<usize>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Origin {
    Kept,
    InPlace,
    Created,
}

struct Writer {
    fixes: Fixes,
    view: View,
    joints: Vec<usize>,
    cut: bool,
}

impl Expected {
    fn new(round: Round, allowed: &Allowed<'_>) -> Result<Self, Difference> {
        let mut writer = Writer {
            fixes: round.fixes,
            view: View::default(),
            joints: Vec::new(),
            cut: false,
        };
        writer.inside(&round.root, Origin::Kept);
        let expected = Self {
            text: writer.view.text,
            joints: writer.joints,
        };
        expected.check(allowed)?;
        let before = source_of(&round.root);
        guard::keeps_operators(round.code, &before, &expected.text, allowed)?;
        Ok(expected)
    }

    fn check(&self, allowed: &Allowed<'_>) -> Result<(), Difference> {
        for syntax in guard::readings(&self.text, allowed) {
            let mut joints = self.joints.iter().copied().peekable();
            for token in Lexer::new(&self.text, syntax) {
                let end = token.start + token.text.len();
                while joints.next_if(|joint| *joint <= token.start).is_some() {}
                if joints.next_if(|joint| *joint < end).is_some() {
                    return Err(guard::merged(&self.text, token));
                }
            }
        }
        Ok(())
    }
}

impl Writer {
    fn inside(&mut self, parent: &ErasedSegment, origin: Origin) {
        if parent.segments().is_empty() {
            self.token(parent, origin);
            return;
        }
        let mut parts = Vec::with_capacity(parent.segments().len());
        for child in parent.segments() {
            let Some(mut found) = self.fixes.remove(&child.id()) else {
                parts.push(Some((child.clone(), origin, false)));
                continue;
            };
            if found.fixes.len() == 2
                && let Some(LintFix::CreateAfter { .. }) = found.fixes.first()
            {
                found.fixes.reverse();
            }
            let only = found.fixes.len() == 1;
            let created = |part: ErasedSegment| Some((part, Origin::Created, true));
            for fix in found.fixes {
                match fix {
                    LintFix::Delete { .. } => parts.push(None),
                    LintFix::CreateBefore { edit, .. } => {
                        parts.extend(edit.into_iter().map(created));
                        parts.push(Some((child.clone(), origin, false)));
                    }
                    LintFix::CreateAfter { edit, .. } => {
                        if only {
                            parts.push(Some((child.clone(), origin, false)));
                        }
                        parts.extend(edit.into_iter().map(created));
                    }
                    LintFix::Replace { edit, .. } => {
                        let origin = if edit.len() == 1 && origin == Origin::Kept {
                            Origin::InPlace
                        } else {
                            Origin::Created
                        };
                        if edit.is_empty() {
                            parts.push(None);
                        }
                        let is_new = origin == Origin::Created;
                        parts.extend(edit.into_iter().map(|part| Some((part, origin, is_new))));
                    }
                }
            }
        }
        for part in parts {
            match part {
                Some((part, origin, is_new)) => {
                    self.cut |= is_new;
                    self.inside(&part, origin);
                    self.cut |= is_new;
                }
                None => self.cut = true,
            }
        }
    }

    fn token(&mut self, token: &ErasedSegment, origin: Origin) {
        let Some(first) = token.raw().chars().next() else {
            return;
        };
        self.view.start(token);
        if self.cut {
            if let Some(last) = self.view.text.chars().last()
                && joins(last, first)
            {
                self.view.text.push(' ');
            }
            self.joints.push(self.view.text.len());
            self.cut = false;
        }
        if origin == Origin::Kept {
            self.view.write(token);
        } else {
            self.view.filled_in = None;
            self.view.text.push_str(token.raw());
        }
    }
}

fn joins(last: char, first: char) -> bool {
    let word = |letter: char| letter.is_alphanumeric() || "_$'\"`".contains(letter);
    let sign = |letter: char| "~!@#%^&|?+-*/<>=:".contains(letter);
    (word(last) && word(first)) || (sign(last) && sign(first))
}
