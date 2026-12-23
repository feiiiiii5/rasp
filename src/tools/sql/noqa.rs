use std::ops::Range;

use anyhow::{Result, anyhow};
use hashbrown::HashSet;
use sqruff_lib::core::linter::core::Linter;
use sqruff_lib::core::rules::noqa::IgnoreMask;
use sqruff_lib::core::rules::{ErasedRule, LintResult};
use sqruff_lib_core::dialects::syntax::SyntaxKind;
use sqruff_lib_core::lint_fix::LintFix;
use sqruff_lib_core::parser::segments::ErasedSegment;

const ONLY_EMPTY_LINES: &[&str] = &["LT12", "LT13", "LT15"];

pub(super) struct Noqa {
    mask: IgnoreMask,
    lines: Vec<Range<usize>>,
}

impl Noqa {
    pub(super) fn of(linter: &Linter, tree: &ErasedSegment, text: &str) -> Result<Option<Self>> {
        if memchr::memmem::find(text.as_bytes(), b"noqa").is_none() {
            return Ok(None);
        }
        let core = |key: &str| linter.config().get(key, "core");
        let except = core("disable_noqa_except")
            .as_string()
            .filter(|value| !value.is_empty());
        if core("disable_noqa").as_bool().unwrap_or(false) && except.is_none() {
            return Ok(None);
        }
        let rules = linter
            .get_rulepack()
            .map_err(|error| anyhow!("{}", error.value))?;
        let rules = Linter::allowed_rule_ref_map(rules.reference_map(), except);
        let mask = IgnoreMask::from_tree(tree, &rules).0;
        let directives: HashSet<usize> = mask
            .generate_warnings_for_unused()
            .into_iter()
            .map(|directive| directive.line_no)
            .collect();
        let mut end = 0;
        let lines = (1..)
            .zip(text.split_inclusive('\n'))
            .filter_map(|(number, line)| {
                let start = end;
                end += line.len();
                directives
                    .contains(&number)
                    .then(|| start..start + line.trim_end_matches(['\r', '\n']).len())
            })
            .collect();
        Ok(Some(Self { mask, lines }))
    }

    pub(super) fn allows(&self, rule: &ErasedRule, result: &LintResult) -> bool {
        let is_masked = |anchor: Option<ErasedSegment>| {
            let there = LintResult::new(anchor, Vec::new(), None, None);
            self.mask.is_masked(&there, Some(rule), false)
        };
        let fixes = &result.fixes;
        let changes_a_line = |fix: &LintFix| changes_lines(fix) && self.line(fix).is_some();
        let is_layout = rule.code().starts_with("LT") && !ONLY_EMPTY_LINES.contains(&rule.code());
        !(is_masked(result.anchor.clone())
            || fixes
                .iter()
                .filter(|fix| !indents_the_next_line(fix))
                .any(|fix| is_masked(Some(fix.anchor().clone())))
            || (!ONLY_EMPTY_LINES.contains(&rule.code()) && fixes.iter().any(changes_a_line))
            || (is_layout && self.moves_code(fixes)))
    }

    fn moves_code(&self, fixes: &[LintFix]) -> bool {
        let mut lines = fixes
            .iter()
            .filter(|fix| changes_code(fix))
            .map(|fix| self.line(fix));
        let first = lines.next();
        first.is_some_and(|first| lines.any(|line| line != first))
    }

    fn line(&self, fix: &LintFix) -> Option<usize> {
        let place = &fix.anchor().get_position_marker()?.source_slice;
        let number = self.lines.partition_point(|line| line.end < place.start);
        self.lines
            .get(number)
            .is_some_and(|line| line.start <= place.end)
            .then_some(number)
    }
}

fn changes_code(fix: &LintFix) -> bool {
    match fix {
        LintFix::Delete { anchor } => anchor.is_code(),
        LintFix::Replace { edit, .. }
        | LintFix::CreateBefore { edit, .. }
        | LintFix::CreateAfter { edit, .. } => edit.iter().any(ErasedSegment::is_code),
    }
}

fn indents_the_next_line(fix: &LintFix) -> bool {
    fix.anchor().is_type(SyntaxKind::Newline) && !changes_lines(fix)
}

pub(super) fn newlines(parts: &[ErasedSegment]) -> usize {
    parts
        .iter()
        .map(|part| part.raw().matches('\n').count())
        .sum()
}

pub(super) fn changes_lines(fix: &LintFix) -> bool {
    match fix {
        LintFix::Delete { anchor } => anchor.raw().contains('\n'),
        LintFix::Replace { anchor, edit, .. } => {
            newlines(std::slice::from_ref(anchor)) != newlines(edit)
        }
        LintFix::CreateBefore { edit, .. } | LintFix::CreateAfter { edit, .. } => {
            newlines(edit) > 0
        }
    }
}
