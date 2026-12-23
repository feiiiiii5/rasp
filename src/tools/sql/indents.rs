use hashbrown::{HashMap, HashSet};
use sqruff_lib::core::rules::LintResult;
use sqruff_lib_core::dialects::syntax::SyntaxKind;
use sqruff_lib_core::lint_fix::LintFix;
use sqruff_lib_core::parser::segments::{ErasedSegment, SegmentBuilder, Tables};

use super::noqa::{changes_lines, newlines};

const MOST_ROUNDS: usize = 8;

pub(super) fn indented_as_if_split(
    file: &ErasedSegment,
    tables: &Tables,
    judge: impl Fn(&ErasedSegment) -> Vec<LintResult>,
) -> Vec<LintResult> {
    let mut results = judge(file);
    let mut breaks = Breaks::of(&results);
    if breaks.places.is_empty() {
        return results;
    }
    let mut added = HashSet::new();
    let mut view = file.clone();
    let mut last = Vec::new();
    for _ in 0..MOST_ROUNDS {
        view = breaks.add_to(&view, tables, &mut added);
        last = judge(&view);
        breaks = Breaks::of(&last);
        if breaks.places.is_empty() {
            break;
        }
    }
    results.retain(asks_for_other_lines);
    results.extend(last.into_iter().filter(|result| {
        let anchors = result.fixes.iter().map(LintFix::anchor);
        !asks_for_other_lines(result)
            && !anchors
                .chain(&result.anchor)
                .any(|anchor| added.contains(&anchor.id()))
    }));
    results
}

fn asks_for_other_lines(result: &LintResult) -> bool {
    result.fixes.iter().any(changes_lines)
}

struct Breaks {
    places: HashMap<u32, LintFix>,
}

impl Breaks {
    fn of(results: &[LintResult]) -> Self {
        let fixes = results.iter().flat_map(|result| &result.fixes);
        let places = fixes
            .filter(|fix| match fix {
                LintFix::Delete { .. } => false,
                LintFix::Replace { anchor, edit, .. } => {
                    newlines(edit) > newlines(std::slice::from_ref(anchor))
                }
                LintFix::CreateBefore { edit, .. } | LintFix::CreateAfter { edit, .. } => {
                    newlines(edit) > 0
                }
            })
            .map(|fix| (fix.anchor().id(), fix.clone()))
            .collect();
        Self { places }
    }

    fn add_to(
        &self,
        node: &ErasedSegment,
        tables: &Tables,
        added: &mut HashSet<u32>,
    ) -> ErasedSegment {
        if node.segments().is_empty() {
            return node.clone();
        }
        let mut parts = Vec::with_capacity(node.segments().len());
        for part in node.segments() {
            let Some(fix) = self.places.get(&part.id()) else {
                parts.push(self.add_to(part, tables, added));
                continue;
            };
            let (LintFix::Replace { edit, .. }
            | LintFix::CreateBefore { edit, .. }
            | LintFix::CreateAfter { edit, .. }) = fix
            else {
                parts.push(part.clone());
                continue;
            };
            let blanks = edit.iter().map(|blank| {
                let id = tables.next_id();
                added.extend([id]);
                let blank = SegmentBuilder::token(id, blank.raw(), blank.get_type());
                match part.get_position_marker() {
                    Some(place) => blank.with_position(place.clone()).finish(),
                    None => blank.finish(),
                }
            });
            if matches!(fix, LintFix::CreateAfter { .. }) {
                parts.push(part.clone());
            }
            parts.extend(blanks);
            if matches!(fix, LintFix::CreateBefore { .. }) {
                parts.push(part.clone());
            }
        }
        node.new(parts)
    }
}

pub(super) fn after_a_gap(file: &ErasedSegment, tables: &Tables) -> Option<(ErasedSegment, u32)> {
    let first = file.segments().first()?;
    if first.is_whitespace() || first.is_meta() {
        return None;
    }
    let id = tables.next_id();
    let gap = SegmentBuilder::token(id, "", SyntaxKind::Whitespace)
        .with_position(first.get_position_marker()?.clone())
        .finish();
    let parts = std::iter::once(&gap).chain(file.segments());
    Some((file.new(parts.cloned().collect()), id))
}
