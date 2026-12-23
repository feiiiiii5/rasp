use std::collections::HashMap;

use oxc_allocator::{Allocator, ArenaVec};
use oxc_formatter_core::{Condition, FormatElement, Interned, LineMode, PrintMode, Tag, TagKind};

pub(crate) fn single_line<'a>(
    allocator: &'a Allocator,
    elements: &[FormatElement<'a>],
) -> Vec<FormatElement<'a>> {
    let mut out = Vec::with_capacity(elements.len());
    let mut seen = HashMap::new();
    collapse(elements, &mut Some((allocator, &mut seen)), &mut out);
    out
}

pub(crate) fn flat_line<'a>(elements: &[FormatElement<'a>]) -> Vec<FormatElement<'a>> {
    let mut out = Vec::with_capacity(elements.len());
    collapse(elements, &mut None, &mut out);
    out
}

type Collapsed<'a> = HashMap<*const FormatElement<'a>, Interned<'a>>;

type Nested<'s, 'a> = Option<(&'a Allocator, &'s mut Collapsed<'a>)>;

fn collapse<'a>(
    elements: &[FormatElement<'a>],
    nested: &mut Nested<'_, 'a>,
    out: &mut Vec<FormatElement<'a>>,
) {
    let mut skipped = 0_usize;
    for element in elements {
        if let FormatElement::Tag(tag) = element
            && tag.kind() == TagKind::ConditionalContent
        {
            match tag {
                Tag::StartConditionalContent(condition) => {
                    if skipped > 0 || Condition::mode(condition) == PrintMode::Expanded {
                        skipped += 1;
                    }
                }
                _ => skipped = skipped.saturating_sub(1),
            }
            continue;
        }
        if skipped > 0 {
            continue;
        }
        match element {
            FormatElement::Line(LineMode::Soft) => {}
            FormatElement::Line(LineMode::SoftOrSpace) => out.push(FormatElement::Space),
            FormatElement::Interned(contents) => {
                let Some((allocator, seen)) = nested else {
                    collapse(contents, nested, out);
                    continue;
                };
                let allocator = *allocator;
                let own = seen.get(&contents.as_ptr()).cloned();
                let own = own.unwrap_or_else(|| {
                    let mut own = Vec::with_capacity(contents.len());
                    collapse(contents, nested, &mut own);
                    let own = Interned::new(ArenaVec::from_iter_in(own, &allocator));
                    if let Some((_, seen)) = nested {
                        seen.insert(contents.as_ptr(), own.clone());
                    }
                    own
                });
                out.push(FormatElement::Interned(own));
            }
            FormatElement::BestFitting(best_fitting) => {
                let Some(&mut (allocator, _)) = nested.as_mut() else {
                    let flat = match best_fitting.most_flat() {
                        [
                            FormatElement::Tag(Tag::StartEntry),
                            contents @ ..,
                            FormatElement::Tag(Tag::EndEntry),
                        ] => contents,
                        contents => contents,
                    };
                    collapse(flat, nested, out);
                    continue;
                };
                let expanded = best_fitting.most_expanded();
                out.push(FormatElement::BestFitting(best_fitting.map_variants(
                    allocator,
                    |variant| {
                        let mut own = Vec::with_capacity(variant.len());
                        collapse(variant, nested, &mut own);
                        if std::ptr::eq(variant, expanded) {
                            space_arguments(&mut own);
                        }
                        ArenaVec::from_iter_in(own, &allocator).into_arena_slice()
                    },
                )));
            }
            element => out.push(element.clone()),
        }
    }
}

fn space_arguments(call: &mut Vec<FormatElement<'_>>) {
    let is_token = |element: &&FormatElement<'_>| !matches!(element, FormatElement::Tag(_));
    while let Some(at) = call.iter().position(|element| is_token(&element))
        && let Some(FormatElement::Interned(inner)) = call.get(at)
    {
        let inner = inner.clone();
        drop(call.splice(at..=at, inner.iter().cloned()));
    }
    let opens = call.iter().find(is_token).is_some_and(|e| is_text(e, "("));
    let closes = call.iter().rfind(is_token).is_some_and(|e| is_text(e, ")"));
    if opens
        && closes
        && let Some(open) = call.iter().position(|element| is_text(element, "("))
        && let Some(close) = call.iter().rposition(|element| is_text(element, ")"))
        && open + 1 < close
    {
        call.insert(close, FormatElement::Space);
        call.insert(open + 1, FormatElement::Space);
    }
}

fn is_text(element: &FormatElement<'_>, wanted: &str) -> bool {
    match element {
        FormatElement::Token { text } => **text == *wanted,
        FormatElement::Text { text, .. } => **text == *wanted,
        _ => false,
    }
}

pub(crate) fn strip_semicolon(elements: &mut Vec<FormatElement<'_>>) {
    if let Some(at) = elements.iter().rposition(is_code)
        && elements
            .get(at)
            .is_some_and(|element| is_text(element, ";"))
    {
        let _ = elements.remove(at);
    }
}

pub(crate) fn strip_function(elements: &mut Vec<FormatElement<'_>>) -> bool {
    let Some(start) = elements
        .iter()
        .position(|element| is_text(element, "function"))
    else {
        return false;
    };
    let Some(open) = elements.iter().rposition(|element| is_text(element, "{")) else {
        return false;
    };
    let Some(close) = elements.iter().rposition(|element| is_text(element, "}")) else {
        return false;
    };
    let space = elements
        .get(..open)
        .and_then(|before| {
            before
                .iter()
                .rposition(|e| !matches!(e, FormatElement::Space | FormatElement::Tag(_)))
        })
        .map_or(open, |last| last + 1);
    if close < open || !matches!(elements.get(start + 1), Some(FormatElement::Space)) {
        return false;
    }
    let dropped = [start, start + 1, open, close];
    let mut index = 0;
    elements.retain(|element| {
        let is_space = matches!(element, FormatElement::Space);
        let keep = !dropped.contains(&index) && !(is_space && (space..open).contains(&index));
        index += 1;
        keep
    });
    true
}

fn is_comment(element: &FormatElement<'_>) -> bool {
    matches!(element, FormatElement::Text { text, .. }
        if text.starts_with("/*") || text.starts_with("//"))
}

fn is_code(element: &FormatElement<'_>) -> bool {
    !matches!(
        element,
        FormatElement::Tag(_)
            | FormatElement::Line(_)
            | FormatElement::Space
            | FormatElement::ExpandParent
            | FormatElement::LineSuffixBoundary
    ) && !is_comment(element)
}

pub(crate) fn strip_parens(elements: &mut Vec<FormatElement<'_>>) {
    let first = elements.iter().position(is_code);
    let last = elements.iter().rposition(is_code);
    if let (Some(first), Some(last)) = (first, last)
        && first < last
        && elements.get(first).is_some_and(|e| is_text(e, "("))
        && elements.get(last).is_some_and(|e| is_text(e, ")"))
    {
        let _ = elements.remove(last);
        let _ = elements.remove(first);
    }
}

pub(crate) fn is_line_comment(element: &FormatElement<'_>) -> bool {
    matches!(element, FormatElement::Text { text, .. } if text.starts_with("//"))
        || matches!(element, FormatElement::Tag(Tag::StartLineSuffix))
}

pub(crate) fn strip_arrow(elements: &mut Vec<FormatElement<'_>>) -> bool {
    let Some(arrow) = elements.iter().rposition(|element| is_text(element, "=>")) else {
        return false;
    };
    elements.truncate(arrow);
    let first = elements.iter().position(is_code);
    let last = elements.iter().rposition(is_code);
    let (Some(first), Some(last)) = (first, last) else {
        return false;
    };
    let in_parens = elements.get(first).is_some_and(|e| is_text(e, "("))
        && elements.get(last).is_some_and(|e| is_text(e, ")"));
    if in_parens && first < last {
        elements.truncate(last);
        elements.drain(..=first);
    }
    in_parens
}
