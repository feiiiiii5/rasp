//! Selector printing.
//! Ports Prettier's `selector-*` cases (postcss-selector-parser) onto oxc-css-parser's structured selector AST.

use std::borrow::Cow;

use cow_utils::CowUtils;

use oxc_css_parser::ast::{
    AttributeSelector, AttributeSelectorMatcherKind, AttributeSelectorValue, Combinator,
    CombinatorKind, ComplexSelector, ComplexSelectorChild, CompoundSelector, CompoundSelectorList,
    InterpolableIdent, InterpolableStr, KeyframeSelector, LessInterpolatedIdentElement,
    NsPrefixKind, Nth, NthIndex, PseudoClassSelector, PseudoClassSelectorArgKind,
    PseudoElementSelector, PseudoElementSelectorArgKind, SelectorList, SimpleSelector,
    TypeSelector, WqName,
};
use oxc_formatter_core::{
    FormatElement, Placeholder, PlaceholderPiece, SourceText, arena_cow_str,
    builders::{
        empty_line, group, hard_line_break, indent, soft_line_break, soft_line_break_or_space, text,
    },
    write,
};

use crate::{
    comments::{self, BlockCommentAfter, FormatCommentBeforeContent},
    format::to_span,
    print::{
        CssFormatter, format_with, less, normalize_whitespace,
        selector_interpolation::{gaps_inside, write_selector_interpolation},
        split_verbatim, value, write_maybe_lowercase,
    },
};

/// Detects an ICSS rule (`:import { ... }` / `:export { ... }`)
/// by walking the first selector's leading pseudo-class instead of scanning raw source,
/// so leading whitespace or `:Import` casing don't fool the check.
pub(super) fn is_icss_selector(list: &SelectorList<'_>) -> bool {
    let Some(first) = list.selectors.first() else { return false };
    let Some(ComplexSelectorChild::CompoundSelector(compound)) = first.children.first() else {
        return false;
    };
    let Some(SimpleSelector::PseudoClass(pseudo)) = compound.children.first() else {
        return false;
    };
    let InterpolableIdent::Literal(ident) = &pseudo.name else { return false };
    matches!(ident.name, "import" | "export")
}

/// How a selector list separates its selectors.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum SelectorListStyle {
    /// `,` + hardline (rule selectors at any nesting level).
    Hard,
    /// `,` + line (inside `@extend`, `@custom-selector`, `@nest`, pseudo args).
    Line,
}

/// Mirrors Prettier's `selector-root`.
pub(super) fn write_selector_list<'a>(
    list: &SelectorList<'a>,
    style: SelectorListStyle,
    f: &mut CssFormatter<'_, 'a>,
) {
    // css-in-js `${}` placeholders: `postcss-selector-parser` degrades on at-words,
    // everything from the selector containing the first placeholder outside a string onwards
    // becomes one garbage token soup whose commas no longer split selectors.
    // Prettier then prints it near-verbatim:
    // - source newlines are preserved (a `,\n` selector-list boundary stays a hardline)
    // - and only intra-line whitespace runs collapse to a single space, a string stays as is
    // Selectors BEFORE the first placeholder still split normally.
    // Only the embedded entry point can contain placeholders;
    // the gate also keeps a literal marker inside
    // (e.g. an attribute value (`[x="@prettier"]`)) in a standalone file from triggering garbage mode.
    //
    // NOTE: `oxc-css-parser` types `${...}` as `Token::Placeholder`,
    // so `SelectorList`'s `,` boundary and each `ComplexSelector` are intact.
    // A structured print (standard multi-selector "one-per-line" rule, printWidth-aware) is possible
    // and would restore consistency with the plain-selector path (`.foo, .bar` splits, so `${a}, ${b}` should too).
    // However, we stay verbatim for Prettier alignment.
    // The first selector holding a placeholder, from which on the list prints verbatim
    let verbatim_from = f.context().template_placeholder().and_then(|placeholder| {
        let source = f.context().source_text();
        let index = list.selectors.iter().position(|complex| {
            let raw = source.text_for(&to_span(complex.span()));
            placeholder.is_in(raw)
                && split_verbatim(raw).any(|(run, verbatim)| !verbatim && placeholder.is_in(run))
        })?;
        Some((index, placeholder))
    });

    if let Some(placeholder) = f.context().template_placeholder()
        && let (Some(first), Some(last)) = (list.selectors.first(), list.selectors.last())
    {
        let source = f.context().source_text();
        let start = first.span().start;
        let last_word = source.slice_range(0, start).split_ascii_whitespace().next_back();
        if last_word.is_some_and(|word| {
            word.starts_with(placeholder.prefix) && !word.ends_with([';', '{', '}', ','])
        }) {
            let end = last.span().end;
            let _ = f.context().comments().take_before(end);
            write_text_with_placeholders(source.slice_range(start, end), placeholder, f);
            return;
        }
    }

    let body = format_with(move |f: &mut CssFormatter<'_, 'a>| {
        for (i, complex) in list.selectors.iter().enumerate() {
            if i > 0 {
                write!(f, ",");
                // A comment trailing the comma stays on the same line:
                // a lone block comment (`a, /* b */ c`), or a run ending in a `//` (`a, /* b */ // c`).
                // A `//` ends the line itself; the separator below then merges into its break.
                let next_start = complex.span().start;
                if let Some(comment) = f.context().comments().peek()
                    && comment.span.end <= next_start
                {
                    let source = f.context().source_text();
                    let prev_end = list.selectors[i - 1].span().end;
                    if comments::classify_gap(source.bytes_range(prev_end, comment.span.start))
                        == comments::Gap::None
                    {
                        let run_end = value::line_comment_run_end(
                            comment.span.start,
                            f.context().comments().iter_remaining(),
                            source,
                        );
                        let upper_bound = run_end.unwrap_or(comment.span.end);
                        value::flush_same_line_comments(comment.span.start, upper_bound, f);
                    }
                }
                match style {
                    SelectorListStyle::Hard => write!(f, hard_line_break()),
                    SelectorListStyle::Line => write!(f, soft_line_break_or_space()),
                }
            }
            // Comments on their own line between selectors
            let start = complex.span().start;
            for &comment in f.context().comments().take_before(start) {
                write!(f, FormatCommentBeforeContent::new(comment, BlockCommentAfter::HardLine));
            }
            if let Some((index, placeholder)) = verbatim_from
                && index == i
            {
                let source = f.context().source_text();
                let end = list.selectors[list.selectors.len() - 1].span().end;
                let raw = source.slice_range(start, end);
                // Comments inside the chunk are part of the verbatim text
                let _ = f.context().comments().take_before(end);
                if index == 0 && raw.starts_with(placeholder.prefix) {
                    write_placeholder_rule_head(raw, placeholder, f);
                    return;
                }
                if let Some(selectors) = degraded_selectors(raw, placeholder) {
                    write_degraded_selectors(&selectors, placeholder, f);
                    return;
                }
                // Emit each source line as a collapsed run of placeholders + text,
                // joined by `hard_line_break()`.
                // The degraded chunk is printed verbatim,
                // but the embedded placeholders must stay typed so the host can splice `${expr}` back.
                for (line_idx, line) in collapsed_lines(raw).iter().enumerate() {
                    if line_idx > 0 {
                        write!(f, hard_line_break());
                    }
                    write_text_with_placeholders(f.allocator().alloc_str(line), placeholder, f);
                }
                return;
            }
            write_complex_selector(complex, f);
        }
    });
    write!(f, group(&body));
}

/// Mirrors Prettier's `selector-selector`.
///
/// group, indented when long (more than 2 simple selectors + combinators).
/// The count is FLAT: each simple selector inside a compound counts on its own (`.x.y:not(...)` = 3),
/// so a broken pseudo arg lands at +4 and its `)` at +2.
///
/// NOTE: That extra indent on combinator-less compounds is arguably a Prettier bug, not a design:
/// upstream keeps removing it one threshold at a time (prettier/prettier#16572 for a lone pseudo, #17541 for 2 nodes),
/// and this `> 2` is what remains.
/// The principled condition would be "has a combinator" (indent only wrapped continuation lines),
/// keeping pseudo args at +2 and `)` at +0.
pub(super) fn write_complex_selector<'a>(
    complex: &ComplexSelector<'a>,
    f: &mut CssFormatter<'_, 'a>,
) {
    write_relative_selector(None, complex, f);
}

fn write_relative_selector<'a>(
    leading: Option<&Combinator>,
    complex: &ComplexSelector<'a>,
    f: &mut CssFormatter<'_, 'a>,
) {
    let source = f.context().source_text();
    let mut flat_len = usize::from(leading.is_some());
    for child in complex.children {
        flat_len += match child {
            ComplexSelectorChild::CompoundSelector(compound) => {
                let gaps: usize =
                    compound.children.iter().map(|simple| gaps_inside(simple, source)).sum();
                compound.children.len() + gaps
            }
            ComplexSelectorChild::Combinator(_) => 1,
        };
    }
    let should_indent = flat_len + extra_selector_parts(complex, source) > 2;

    let body = format_with(move |f: &mut CssFormatter<'_, 'a>| {
        if let Some(combinator) = leading {
            write_combinator(combinator, true, false, f);
        }
        for (i, child) in complex.children.iter().enumerate() {
            match child {
                ComplexSelectorChild::CompoundSelector(compound) => {
                    write_compound_selector(compound, f);
                }
                ComplexSelectorChild::Combinator(combinator) => {
                    write_combinator(combinator, i == 0, i + 1 == complex.children.len(), f);
                }
            }
        }
    });

    if should_indent {
        write!(f, group(&indent(&body)));
    } else {
        write!(f, group(&body));
    }
}

fn extra_selector_parts(complex: &ComplexSelector<'_>, source: SourceText<'_>) -> usize {
    let compounds = complex.children.iter().filter_map(|child| match child {
        ComplexSelectorChild::CompoundSelector(compound) => Some(compound),
        ComplexSelectorChild::Combinator(_) => None,
    });
    compounds.flat_map(|compound| compound.children).map(|simple| extra_parts(simple, source)).sum()
}

fn extra_parts(simple: &SimpleSelector<'_>, source: SourceText<'_>) -> usize {
    let (name, has_marker) = match simple {
        SimpleSelector::Class(class) => (Some(&class.name), true),
        SimpleSelector::Id(id) => (Some(&id.name), true),
        SimpleSelector::Nesting(nesting) => (nesting.suffix.as_ref(), true),
        SimpleSelector::Type(TypeSelector::TagName(tag)) => (Some(&tag.name.name), false),
        _ => return 0,
    };
    let Some(name) = name else { return 0 };
    let raw = source.text_for(&to_span(name.span())).as_bytes();
    let escaped = raw.windows(2).filter(|pair| matches!(*pair, b"\\." | b"\\#")).count();
    let InterpolableIdent::LessInterpolated(name) = name else { return escaped };
    let is_static = |part: &_| matches!(part, LessInterpolatedIdentElement::Static(_));
    let interpolated = name.elements.iter().filter(|part| !is_static(part)).count();
    let has_first = has_marker || name.elements.first().is_some_and(is_static);
    (escaped + interpolated).saturating_sub(usize::from(!has_first))
}

/// Mirrors Prettier's `selector-combinator`.
/// Breakable line BEFORE the combinator, space after.
fn write_combinator(
    combinator: &Combinator,
    is_first: bool,
    is_last: bool,
    f: &mut CssFormatter<'_, '_>,
) {
    match &combinator.kind {
        CombinatorKind::Descendant => {
            write!(f, soft_line_break_or_space());
        }
        kind => {
            if !is_first {
                write!(f, soft_line_break_or_space());
            }
            match kind {
                CombinatorKind::Child if is_deep_combinator(combinator, f) => write!(f, ">>>"),
                CombinatorKind::Child => write!(f, ">"),
                CombinatorKind::NextSibling => write!(f, "+"),
                CombinatorKind::LaterSibling => write!(f, "~"),
                CombinatorKind::Column => write!(f, "||"),
                // Deprecated shadow-DOM combinators (`/deep/` and less.js's `/name/` (`/shadow/`));
                // print as written: the tools give a meaning match it case-sensitively
                CombinatorKind::Deep | CombinatorKind::Slashed => {
                    let span = to_span(combinator.span);
                    write!(f, text(f.context().source_text().text_for(&span)));
                }
                CombinatorKind::ShadowChild => write!(f, "^"),
                CombinatorKind::ShadowDescendant => write!(f, "^^"),
                CombinatorKind::Descendant => unreachable!(),
            }
            if !is_last {
                write!(f, " ");
            }
        }
    }
}

fn is_deep_combinator(combinator: &Combinator, f: &CssFormatter<'_, '_>) -> bool {
    f.context().source_text()[combinator.span.start as usize..].starts_with(">>>")
}

fn write_compound_selector<'a>(compound: &CompoundSelector<'a>, f: &mut CssFormatter<'_, 'a>) {
    for child in compound.children {
        write_simple_selector(child, f);
    }
}

/// `, `-joined compound selectors inside a pseudo-class/-element arg.
pub(super) fn write_compound_selector_list<'a>(
    list: &CompoundSelectorList<'a>,
    f: &mut CssFormatter<'_, 'a>,
) {
    for (i, compound) in list.selectors.iter().enumerate() {
        if i > 0 {
            write!(f, [",", soft_line_break_or_space()]);
        }
        write_compound_selector(compound, f);
    }
}

fn write_simple_selector<'a>(selector: &SimpleSelector<'a>, f: &mut CssFormatter<'_, 'a>) {
    let source = f.context().source_text();
    match selector {
        SimpleSelector::Class(class) => {
            write!(
                f,
                if source.text_for(&to_span(class.span)).starts_with('/') { "/" } else { "." }
            );
            write_interpolable_ident(&class.name, f);
        }
        SimpleSelector::Id(id) => {
            write!(f, "#");
            write_interpolable_ident(&id.name, f);
        }
        SimpleSelector::Type(type_selector) => write_type_selector(type_selector, f),
        SimpleSelector::Attribute(attribute) => write_attribute_selector(attribute, f),
        SimpleSelector::PseudoClass(pseudo) => write_pseudo_class(pseudo, f),
        SimpleSelector::PseudoElement(pseudo) => write_pseudo_element(pseudo, f),
        SimpleSelector::Nesting(nesting) => {
            write!(f, "&");
            if let Some(suffix) = &nesting.suffix {
                write_interpolable_ident(suffix, f);
            }
        }
        // Sass `%placeholder` and Less `50%` (outside `@keyframes`): print as written, like Prettier
        SimpleSelector::LessPercentage(_) | SimpleSelector::SassPlaceholder(_) => {
            let span = to_span(selector.span());
            write!(f, text(source.text_for(&span)));
        }
    }
}

pub(super) fn write_interpolable_ident<'a>(
    ident: &InterpolableIdent<'a>,
    f: &mut CssFormatter<'_, 'a>,
) {
    // A css-in-js placeholder becomes a typed marker the host replaces with `${expr}`.
    if let InterpolableIdent::Placeholder(placeholder) = ident {
        super::write_placeholder(placeholder, f);
        return;
    }

    if let InterpolableIdent::SassInterpolated(interp) = ident {
        write_selector_interpolation(interp, f);
        return;
    }

    let source = f.context().source_text();
    let span = to_span(ident.span());
    let raw = source.text_for(&span);
    // Multi-line interpolations collapse to single spaces
    if raw.contains('\n') || raw.contains('\r') {
        let joined = normalize_whitespace(raw);
        write!(f, text(f.allocator().alloc_str(&joined)));
    } else {
        write!(f, text(raw));
    }
}

fn write_placeholder_rule_head<'a>(
    raw: &'a str,
    placeholder: Placeholder<'_>,
    f: &mut CssFormatter<'_, 'a>,
) {
    let is_name_end = |c: char| c.is_ascii_whitespace() || "(){}\"'\\;/[".contains(c);
    let (name, after_name) = raw.split_at(raw.find(is_name_end).unwrap_or(raw.len()));
    let params = after_name.trim_ascii_start();
    let gap = &after_name[..after_name.len() - params.len()];
    write_text_with_placeholders(name, placeholder, f);
    if !gap.is_empty() {
        match gap.matches('\n').count() {
            0 => write!(f, " "),
            1 => write!(f, hard_line_break()),
            _ => write!(f, empty_line()),
        }
    }
    write_text_with_placeholders(params, placeholder, f);
}

fn degraded_selectors<'a>(raw: &'a str, placeholder: Placeholder<'_>) -> Option<Vec<Vec<&'a str>>> {
    const VERBATIM: &[char] = &['{', '}', '\'', '\\', '/', ';'];
    const SEPARATORS: &[char] = &[',', '>', '+', '~'];
    if raw.contains(VERBATIM) {
        return None;
    }
    let mut selectors = vec![Vec::new()];
    for word in raw.split_ascii_whitespace() {
        let structured = word.find(placeholder.prefix).map_or(word, |at| &word[..at]);
        let is_plain = structured.len() == word.len();
        let ends_selector = is_plain && word.ends_with(',');
        let name = if ends_selector { &word[..word.len() - 1] } else { structured };
        if !has_simple_arguments(structured)
            || word[structured.len()..].contains(['(', ')', '[', ']', '"'])
            || (ends_selector && name.is_empty())
            || (name.contains(SEPARATORS) && !is_combinator_word(word))
        {
            return None;
        }
        selectors.last_mut()?.push(if ends_selector { name } else { word });
        if ends_selector {
            selectors.push(Vec::new());
        }
    }
    Some(selectors)
}

fn has_simple_arguments(word: &str) -> bool {
    let mut rest = word;
    while let Some(start) = rest.find(['(', ')', '[', ']', '"']) {
        let after = &rest[start + 1..];
        let argument = match rest.as_bytes()[start] {
            b'(' => after.split_once(')').filter(|(argument, _)| {
                argument.chars().all(|c| c.is_ascii_alphabetic() || ":.#-_".contains(c))
            }),
            b'[' => after.split_once(']').filter(|(argument, _)| {
                argument.split_once("=\"").map_or(!argument.contains(['=', '"']), |(_, value)| {
                    value.strip_suffix('"').is_some_and(|value| !value.contains('"'))
                })
            }),
            _ => None,
        };
        let Some((_, after)) = argument else { return false };
        rest = after;
    }
    true
}

fn is_combinator_word(word: &str) -> bool {
    matches!(word, ">" | "+" | "~")
}

fn write_degraded_selectors<'a>(
    selectors: &[Vec<&'a str>],
    placeholder: Placeholder<'_>,
    f: &mut CssFormatter<'_, 'a>,
) {
    for (i, words) in selectors.iter().enumerate() {
        if i > 0 {
            write!(f, [",", hard_line_break()]);
        }
        let body = format_with(|f: &mut CssFormatter<'_, 'a>| {
            let mut after_combinator = false;
            for (i, word) in words.iter().enumerate() {
                if after_combinator {
                    write!(f, " ");
                } else if i > 0 {
                    write!(f, soft_line_break_or_space());
                }
                write_text_with_placeholders(word, placeholder, f);
                after_combinator = is_combinator_word(word);
            }
        });
        write!(f, group(&indent(&body)));
    }
}

/// Emit verbatim text (e.g. selector garbage-mode source) that may embed placeholders,
/// splitting each into a typed [`FormatElement::EmbedPlaceholder`] so the host can splice `${expr}` back.
///
/// Unlike the structurally-parsed positions, garbage mode prints degraded source verbatim,
/// so the markers are recovered from the text here.
/// A line break left in it is a string's or a comment's, which breaks no group as in [`value::write_attribute_str`].
fn write_text_with_placeholders<'a>(
    source: &'a str,
    placeholder: Placeholder<'_>,
    f: &mut CssFormatter<'_, 'a>,
) {
    for piece in placeholder.pieces(source) {
        match piece {
            PlaceholderPiece::Text(run) => write!(f, text(run).without_expand_parent()),
            PlaceholderPiece::Index(index) => {
                if let Ok(index) = u32::try_from(index) {
                    f.write_element(FormatElement::EmbedPlaceholder(index));
                } else {
                    // No index of the host's: verbatim, as any other text
                    let mut verbatim = String::new();
                    placeholder.write(&mut verbatim, index);
                    write!(f, text(f.allocator().alloc_str(&verbatim)));
                }
            }
        }
    }
}

/// `raw` split at its line breaks outside a string or a block comment (one in them stays in its line),
/// each line through [`normalize_whitespace`].
/// Source newlines are normalized to `\n` by `parse_stylesheet`, so splitting on `\n` is enough.
fn collapsed_lines(raw: &str) -> Vec<String> {
    let mut lines = Vec::new();
    let (mut start, mut offset) = (0, 0);
    for (run, verbatim) in split_verbatim(raw) {
        if !verbatim {
            for (i, _) in run.match_indices('\n') {
                lines.push(normalize_whitespace(&raw[start..offset + i]));
                start = offset + i + 1;
            }
        }
        offset += run.len();
    }
    lines.push(normalize_whitespace(&raw[start..]));
    lines
}

fn write_wq_name<'a>(name: &WqName<'a>, f: &mut CssFormatter<'_, 'a>) {
    if let Some(prefix) = &name.prefix {
        if let Some(kind) = &prefix.kind {
            match kind {
                NsPrefixKind::Ident(ident) => write_interpolable_ident(ident, f),
                NsPrefixKind::Universal(_) => write!(f, "*"),
            }
        }
        write!(f, "|");
    }
    write_interpolable_ident(&name.name, f);
}

/// Mirrors Prettier's `selector-tag`.
/// Lowercase `from`/`to` inside `@keyframes`;
/// HTML tag names are printed as-is (`adjustNumbers` is a no-op for plain identifiers).
fn write_type_selector<'a>(type_selector: &TypeSelector<'a>, f: &mut CssFormatter<'_, 'a>) {
    match type_selector {
        TypeSelector::TagName(tag) => write_wq_name(&tag.name, f),
        TypeSelector::Universal(universal) => {
            if let Some(prefix) = &universal.prefix {
                if let Some(kind) = &prefix.kind {
                    match kind {
                        NsPrefixKind::Ident(ident) => write_interpolable_ident(ident, f),
                        NsPrefixKind::Universal(_) => write!(f, "*"),
                    }
                }
                write!(f, "|");
            }
            write!(f, "*");
        }
    }
}

/// Mirrors Prettier's `selector-attribute`.
fn write_attribute_selector<'a>(attribute: &AttributeSelector<'a>, f: &mut CssFormatter<'_, 'a>) {
    let source = f.context().source_text();
    write!(f, "[");
    write_wq_name(&attribute.name, f);
    if let Some(matcher) = &attribute.matcher {
        match matcher.kind {
            AttributeSelectorMatcherKind::Exact => write!(f, "="),
            AttributeSelectorMatcherKind::MatchWord => write!(f, "~="),
            AttributeSelectorMatcherKind::ExactOrPrefixThenHyphen => write!(f, "|="),
            AttributeSelectorMatcherKind::Prefix => write!(f, "^="),
            AttributeSelectorMatcherKind::Suffix => write!(f, "$="),
            AttributeSelectorMatcherKind::Substring => write!(f, "*="),
        }
    }
    if let Some(value) = &attribute.value {
        match value {
            // Unquoted values get quoted (Prettier's `quoteAttributeValue`).
            AttributeSelectorValue::Ident(ident) => {
                let raw = source.text_for(&to_span(ident.span()));
                if raw.contains(['"', '\'']) {
                    write!(f, text(raw));
                } else {
                    let quote = f.options().quote_style.as_str();
                    write!(f, [text(quote), text(raw), text(quote)]);
                }
            }
            AttributeSelectorValue::Str(InterpolableStr::Literal(str)) => {
                value::write_attribute_str(str, f);
            }
            // Interpolated string (`[x="#{$v}"]`):
            // re-quote the outer quotes per `singleQuote`, keep the `#{}` content verbatim.
            AttributeSelectorValue::Str(istr) => {
                value::write_requoted_verbatim(to_span(istr.span()), f);
            }
            // `[class^=~'...']`: hugs and re-quotes like `value::write_less_escaped_str`
            // (a comment in a selector takes the raw path, so none reaches here)
            AttributeSelectorValue::LessEscapedStr(escaped) => {
                write!(f, "~");
                value::write_attribute_str(&escaped.str, f);
            }
            // TokenSeq: unusual values like `[attr=;]` stay verbatim
            AttributeSelectorValue::Percentage(_)
            | AttributeSelectorValue::Number(_)
            | AttributeSelectorValue::Dimension(_)
            | AttributeSelectorValue::TokenSeq(_) => {
                let span = to_span(value.span());
                write!(f, text(source.text_for(&span)));
            }
        }
    }
    if let Some(modifier) = &attribute.modifier {
        write!(f, " ");
        let span = to_span(modifier.ident.span());
        write!(f, text(source.text_for(&span)));
    }
    write!(f, "]");
}

/// Mirrors Prettier's `selector-pseudo`.
fn write_pseudo_class<'a>(pseudo: &PseudoClassSelector<'a>, f: &mut CssFormatter<'_, 'a>) {
    let source = f.context().source_text();
    write!(f, ":");
    let name_span = to_span(pseudo.name.span());
    write_maybe_lowercase(source.text_for(&name_span), f);
    if let Some(arg) = &pseudo.arg {
        let is_nth = source
            .text_for(&name_span)
            .get(..4)
            .is_some_and(|start| start.eq_ignore_ascii_case("nth-"));
        write_pseudo_args_group(
            |f| write_pseudo_class_arg(&arg.kind, is_nth, to_span(arg.r_paren).start, f),
            f,
        );
    }
}

/// The breakable parens around pseudo args:
/// inline when they fit, own-line parens + indented args on overflow.
/// Shared with the statement-position `&:extend(...)` (less.rs),
/// so both `:extend()` positions keep the same layout by construction.
pub(super) fn write_pseudo_args_group<'a>(
    args: impl Fn(&mut CssFormatter<'_, 'a>),
    f: &mut CssFormatter<'_, 'a>,
) {
    let body = format_with(move |f: &mut CssFormatter<'_, 'a>| {
        write!(f, soft_line_break());
        args(f);
    });
    write!(
        f,
        group(&format_with(move |f: &mut CssFormatter<'_, 'a>| {
            write!(f, "(");
            write!(f, indent(&body));
            write!(f, soft_line_break());
            write!(f, ")");
        }))
    );
}

fn write_pseudo_class_arg<'a>(
    kind: &PseudoClassSelectorArgKind<'a>,
    is_nth: bool,
    r_paren: u32,
    f: &mut CssFormatter<'_, 'a>,
) {
    let source = f.context().source_text();
    match kind {
        PseudoClassSelectorArgKind::SelectorList(list) => {
            write_selector_list_inline(list, f);
        }
        PseudoClassSelectorArgKind::RelativeSelectorList(list) => {
            for (i, selector) in list.selectors.iter().enumerate() {
                if i > 0 {
                    write!(f, ",");
                    write!(f, soft_line_break_or_space());
                }
                write_relative_selector(
                    selector.combinator.as_ref(),
                    &selector.complex_selector,
                    f,
                );
            }
        }
        PseudoClassSelectorArgKind::CompoundSelectorList(list) => {
            write_compound_selector_list(list, f);
        }
        PseudoClassSelectorArgKind::Ident(ident) => write_interpolable_ident(ident, f),
        PseudoClassSelectorArgKind::Nth(nth) => write_nth(nth, f),
        // `:extend(...)`:
        // structured like any pseudo selector list (spacing normalized), breaking only on overflow.
        // The enclosing pseudo group owns the parens and the break.
        // The statement form (`&:extend(...)`, see less.rs) shares this writer.
        PseudoClassSelectorArgKind::LessExtendList(list) => {
            less::write_less_extend_list(list, r_paren, f);
        }
        // Number, LanguageRangeList, TokenSeq: print the source verbatim.
        // An unknown name's arg is `<any-value>` per spec, so it is raw (AGENTS.md "Printing raw vs typed").
        // NOTE: Prettier differs, `postcss-selector-parser` reparses every pseudo arg as selectors
        // and normalizes them (`:lang('de')` -> `:lang("de")`, `:foo(.a [x='y'])` -> `[x="y"]`).
        _ => {
            let span = to_span(kind.span());
            let raw = source.text_for(&span);
            if !raw.trim().is_empty() {
                let spaced = if is_nth { space_plus_signs(raw) } else { Cow::Borrowed(raw) };
                write!(f, text(arena_cow_str(&spaced, f)));
            }
        }
    }
}

fn space_plus_signs(raw: &str) -> Cow<'_, str> {
    let mut out = String::with_capacity(raw.len() + 4);
    let mut rest = raw;
    while let Some(c) = rest.chars().next() {
        if rest.starts_with("#{") {
            let Some(end) = rest.find('}') else {
                return Cow::Borrowed(raw);
            };
            let (interpolation, after) = rest.split_at(end + 1);
            if interpolation[2..].contains(['{', '"', '\'', '\\', '/']) {
                return Cow::Borrowed(raw);
            }
            out.push_str(interpolation);
            rest = after;
            continue;
        }
        let after = &rest[c.len_utf8()..];
        let follows_a_term = out.trim_ascii_end().ends_with(|c: char| c.is_ascii_alphanumeric());
        if c == '+' && follows_a_term && !after.trim_ascii().is_empty() {
            out.truncate(out.trim_ascii_end().len());
            out.push_str(" + ");
            rest = after.trim_ascii_start();
            continue;
        }
        if c.is_ascii_whitespace() && after.trim_ascii_start().starts_with("of ") {
            break;
        }
        if !(c.is_ascii_alphanumeric() || c.is_ascii_whitespace() || matches!(c, '+' | '-')) {
            return Cow::Borrowed(raw);
        }
        out.push(c);
        rest = after;
    }
    out.push_str(rest);
    if out == raw { Cow::Borrowed(raw) } else { Cow::Owned(out) }
}

/// `:nth-child()` argument.
/// `postcss-selector-parser` tokenizes `An+B` so that a `+` becomes a combinator (printed with one space on both sides)
/// while a `-` stays glued inside the word;
/// digit-led words land in `selector-unknown` and get `maybeToLowerCase`d,
/// letter-led ones are tags and keep their case.
/// `odd`/`even`/integers print verbatim.
fn write_nth<'a>(nth: &Nth<'a>, f: &mut CssFormatter<'_, 'a>) {
    let source = f.context().source_text();
    let index_span = to_span(nth.index.span());
    let raw = source.text_for(&index_span);
    match &nth.index {
        NthIndex::AnPlusB(_) => {
            let normalized = normalize_an_plus_b(raw);
            write!(f, text(arena_cow_str(&normalized, f)));
        }
        NthIndex::Odd(_) | NthIndex::Even(_) | NthIndex::Integer(_) => {
            write!(f, text(raw));
        }
    }
    if let Some(matcher) = &nth.matcher {
        write!(f, " ");
        let matcher_span = to_span(matcher.span);
        if let Some(selector) = &matcher.selector {
            // The `of` keyword as written, then the selector list
            let keyword_end = selector.span().start;
            let keyword = source.slice_range(matcher_span.start, keyword_end).trim_ascii_end();
            write!(f, [text(keyword), " "]);
            write_selector_list_inline(selector, f);
        } else {
            write!(f, text(source.text_for(&matcher_span)));
        }
    }
}

/// Normalize an `An+B` expression:
/// exactly one space around each `+` between terms,
/// digit-led segments lowercased, other whitespace printed as one space (a glued `-` stays glued).
///
/// A leading sign stays glued, since the An+B grammar forbids whitespace after it.
fn normalize_an_plus_b(raw: &str) -> Cow<'_, str> {
    let bytes = raw.as_bytes();
    if !bytes.iter().any(|&b| b == b'+' || b.is_ascii_uppercase() || b.is_ascii_whitespace()) {
        return Cow::Borrowed(raw);
    }

    let mut out = String::with_capacity(raw.len() + 4);
    let mut seen_term = false;
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'+' {
            while out.ends_with(' ') {
                out.pop();
            }
            if seen_term {
                out.push(' ');
            }
            out.push('+');
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            if seen_term && i < bytes.len() {
                out.push(' ');
            }
        } else if b.is_ascii_whitespace() {
            if !out.ends_with(' ') {
                out.push(' ');
            }
            i += 1;
        } else {
            seen_term = true;
            let start = i;
            while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'+' {
                i += 1;
            }
            let segment = &raw[start..i];
            if segment.as_bytes()[0].is_ascii_digit() {
                out.push_str(&segment.cow_to_ascii_lowercase());
            } else {
                out.push_str(segment);
            }
        }
    }
    Cow::Owned(out)
}

/// Selector list inside pseudo args: `,` + line.
fn write_selector_list_inline<'a>(list: &SelectorList<'a>, f: &mut CssFormatter<'_, 'a>) {
    for (i, complex) in list.selectors.iter().enumerate() {
        if i > 0 {
            write!(f, ",");
            write!(f, soft_line_break_or_space());
        }
        write_complex_selector(complex, f);
    }
}

fn write_pseudo_element<'a>(pseudo: &PseudoElementSelector<'a>, f: &mut CssFormatter<'_, 'a>) {
    let source = f.context().source_text();
    write!(f, "::");
    let name_span = to_span(pseudo.name.span());
    write_maybe_lowercase(source.text_for(&name_span), f);
    if let Some(arg) = &pseudo.arg {
        write!(f, "(");
        match &arg.kind {
            PseudoElementSelectorArgKind::CompoundSelector(compound) => {
                write_compound_selector(compound, f);
            }
            // Sass extend output produces lists (`::slotted(.c.d, .d.e)`)
            PseudoElementSelectorArgKind::CompoundSelectorList(list) => {
                write_compound_selector_list(list, f);
            }
            PseudoElementSelectorArgKind::Ident(ident) => write_interpolable_ident(ident, f),
            // CSS Shadow Parts allows `::part(tab active)`: idents joined by one space
            PseudoElementSelectorArgKind::IdentList(list) => {
                for (i, ident) in list.idents.iter().enumerate() {
                    if i > 0 {
                        write!(f, " ");
                    }
                    write_interpolable_ident(ident, f);
                }
            }
            PseudoElementSelectorArgKind::TokenSeq(seq) => {
                let span = to_span(seq.span());
                write!(f, text(source.text_for(&span)));
            }
        }
        write!(f, ")");
    }
}

/// Lowercase `from` / `to` keyframe selectors; keep percentages as numbers.
pub(super) fn write_keyframe_selector<'a>(
    selector: &KeyframeSelector<'a>,
    f: &mut CssFormatter<'_, 'a>,
) {
    let source = f.context().source_text();
    match selector {
        KeyframeSelector::Ident(ident) => match ident {
            // Only `from`/`to` lowercase (Prettier's `isKeyframeAtRuleKeywords`);
            // oxc-css-parser flags anything else as a recoverable error anyway.
            InterpolableIdent::Literal(lit) => {
                let lower = source.text_for(&to_span(lit.span)).cow_to_ascii_lowercase();
                write!(f, text(arena_cow_str(&lower, f)));
            }
            // Interpolations reprint structurally:
            // idents/variables keep their case, dimensions/strings get value normalization.
            InterpolableIdent::SassInterpolated(interp) => {
                let selector = format_with(move |f: &mut CssFormatter<'_, 'a>| {
                    write_selector_interpolation(interp, f);
                });
                write!(f, group(&selector));
            }
            InterpolableIdent::LessInterpolated(_) => {
                let span = to_span(ident.span());
                write!(f, text(source.text_for(&span)));
            }
            // Currently, a placeholder is never a real keyframe selector,
            // but keep the marker typed for the host if one ever lands here.
            InterpolableIdent::Placeholder(placeholder) => {
                super::write_placeholder(placeholder, f);
            }
        },
        KeyframeSelector::Percentage(percentage) => {
            write!(f, text(source.text_for(&to_span(percentage.span))));
        }
        // Scroll-driven animations: `entry 0%` etc.
        // The range name keeps its case: from/to lowercasing applies only to the bare-`Ident` arm above.
        KeyframeSelector::TimelineRange(range) => {
            write_interpolable_ident(&range.name, f);
            write!(f, " ");
            write!(f, text(source.text_for(&to_span(range.percentage.span))));
        }
    }
}
