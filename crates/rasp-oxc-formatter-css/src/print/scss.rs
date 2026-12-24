//! SCSS-specific printing: variable declarations, maps, lists,
//! control directives, mixins/includes/functions, module system.

use oxc_css_parser::ast::{
    ComponentValue, ImportantAnnotation, InterpolableIdent, InterpolableStr,
    SassBinaryOperatorKind, SassEach, SassFor, SassForBoundaryKind, SassForward,
    SassForwardVisibility, SassForwardVisibilityModifierKind, SassFunction, SassIfAtRule,
    SassInclude, SassList, SassMap, SassMapItem, SassMixin, SassModuleConfig, SassParameters,
    SassUnaryOperatorKind, SassUse, SassUseNamespaceKind, SassVariableDeclaration,
};
use oxc_formatter_core::{
    Format, SourceText,
    builders::{
        FillBuilder, dedent, empty_line, expand_parent, group, hard_line_break, if_group_breaks,
        indent, soft_line_break, soft_line_break_or_space, space, text,
    },
    format_args, write,
};
use oxc_span::Span;

use crate::{
    comments::{self, BlockCommentAfter, FormatCommentBeforeContent, FormatLineCommentSuffix},
    context::CssFormatContext,
    format::to_span,
    print::{
        CssFormatter, format_with, is_glued,
        pair::write_pair,
        statement,
        value::{self, ValueContext},
    },
};

/// `$var: value !flags;`
pub(super) fn write_sass_variable_declaration<'a>(
    decl: &SassVariableDeclaration<'a>,
    f: &mut CssFormatter<'_, 'a>,
) {
    let source = f.context().source_text();
    if let Some(namespace) = &decl.namespace {
        let span = to_span(namespace.span());
        write!(f, [text(source.text_for(&span)), "."]);
    }
    write!(f, "$");
    let name_span = to_span(decl.name.name.span());
    write!(f, text(source.text_for(&name_span)));
    let value_start = decl.value.span().start;
    statement::write_between(name_span.end, decl.colon_span.end, Some(value_start), f);
    let ctx = ValueContext {
        decl_prop: Some("$"),
        map_break: true,
        sole_interpolation: value::is_single_sass_interpolation(std::slice::from_ref(&decl.value)),
        ..ValueContext::default()
    };
    if let Some(important) = trailing_important(&decl.value) {
        write_value_before_important(&decl.value, ctx, f);
        value::write_trailing_important(important, f);
    } else {
        write_top_level_value(&decl.value, ctx, f);
    }

    for flag in decl.flags {
        let span = to_span(flag.span());
        let pending = f.context().comments().take_before(span.start);
        let is_single = pending.iter().filter(|comment| comment.inline).count() == 1;
        for &comment in pending {
            if comment.inline && is_single {
                write!(f, FormatLineCommentSuffix::new(comment).with_leading_space());
            } else if comment.inline {
                write!(f, " ");
                write!(f, FormatCommentBeforeContent::new(comment, BlockCommentAfter::None));
            } else {
                write!(f, space());
                comments::write_comment_text(comment, f);
            }
        }
        write!(f, space());
        write!(f, text(source.text_for(&span)));
    }
    statement::write_terminator_tail_comments(decl.span().end, f);
}

/// `("a",)` / `$x: "a",`: a single element followed by a comma is a one-element LIST in Sass,
/// and `"a"` alone is a string (dart-sass `type-of`), so the comma is the value and is kept regardless of `trailing_commas`.
/// Multi-element lists drop theirs (the list is a list without it).
/// `comma_spans` holds one span per source comma, so a lone element with a span means a trailing comma.
/// Not a concern for CSS declarations (dart-sass serializes both as `"a"`) nor Less (no list/scalar split).
pub(super) fn is_single_item_list(list: &SassList<'_>) -> bool {
    list.elements.len() == 1 && list.comma_spans.is_some_and(|s| !s.is_empty())
}

/// Start offset of the source comma after element `i` (for [`value::write_group_comma`]).
pub(super) fn list_comma_start(list: &SassList<'_>, i: usize) -> Option<u32> {
    list.comma_spans.and_then(|s| s.get(i)).map(|sp| sp.start)
}

/// Whether [`write_top_level_value`] prints `value` one comma entry per line:
/// a comma list whose entries have multiple parts or carry comments, except under a custom property.
/// Such a list indents itself, callers must not add a level.
pub(super) fn top_level_value_breaks_hard<'a>(
    value: &ComponentValue<'a>,
    ctx: ValueContext<'a>,
    f: &CssFormatter<'_, 'a>,
) -> bool {
    comma_groups(value)
        .is_some_and(|groups| groups_break_hard(&groups, to_span(value.span()), ctx, f))
}

type CommaGroup<'b, 'a> = (&'b [ComponentValue<'a>], Option<u32>);

fn comma_groups<'b, 'a>(value: &'b ComponentValue<'a>) -> Option<Vec<CommaGroup<'b, 'a>>> {
    let (elements, comma_spans) = match value {
        ComponentValue::SassList(list) => (list.elements, list.comma_spans?),
        ComponentValue::LessList(list) => (list.elements, list.comma_spans?),
        _ => return None,
    };
    let groups = elements.iter().enumerate().map(|(i, el)| {
        let group = match el {
            ComponentValue::SassList(inner) if inner.comma_spans.is_none() => inner.elements,
            ComponentValue::LessList(inner) if inner.comma_spans.is_none() => inner.elements,
            other => std::slice::from_ref(other),
        };
        (group, comma_spans.get(i).map(|sp| sp.start))
    });
    Some(groups.collect())
}

fn groups_break_hard<'a>(
    groups: &[CommaGroup<'_, 'a>],
    value_span: Span,
    ctx: ValueContext<'a>,
    f: &CssFormatter<'_, 'a>,
) -> bool {
    if groups.len() < 2 || ctx.is_custom_property() {
        return false;
    }
    let has_comments = f
        .context()
        .comments()
        .iter_before(value_span.end)
        .any(|c| c.span.start >= value_span.start);
    has_comments
        || groups
            .iter()
            .enumerate()
            .any(|(position, (group, _))| value::comma_group_is_multi(group, position, f))
}

fn trailing_important<'b, 'a>(
    value: &'b ComponentValue<'a>,
) -> Option<&'b ImportantAnnotation<'a>> {
    let ComponentValue::SassList(list) = value else { return None };
    match list.elements {
        [_, .., ComponentValue::ImportantAnnotation(important)] if list.comma_spans.is_none() => {
            Some(important)
        }
        [_, .., last @ ComponentValue::SassList(_)] => trailing_important(last),
        _ => None,
    }
}

fn write_value_before_important<'a>(
    value: &ComponentValue<'a>,
    ctx: ValueContext<'a>,
    f: &mut CssFormatter<'_, 'a>,
) {
    let group_ctx = ValueContext { paren_break: false, ..ctx };
    if let Some(mut groups) = comma_groups(value) {
        if let Some((last, _)) = groups.last_mut() {
            *last = &last[..last.len() - 1];
        }
        let force_hard_line = groups_break_hard(&groups, to_span(value.span()), group_ctx, f);
        value::write_value_groups(&groups, group_ctx, force_hard_line, false, f);
    } else if let ComponentValue::SassList(list) = value {
        match list.elements {
            [value, _] => write_top_level_value(value, ctx, f),
            elements => value::write_comma_group(&elements[..elements.len() - 1], group_ctx, f),
        }
    }
}

/// A single `ComponentValue` in declaration-value position:
/// comma-separated `SassList`s get Prettier's top-level list layout
/// (one entry per line when any entry has multiple parts).
pub(super) fn write_top_level_value<'a>(
    value: &ComponentValue<'a>,
    ctx: ValueContext<'a>,
    f: &mut CssFormatter<'_, 'a>,
) {
    if ctx.decl_prop == Some("$")
        && let ComponentValue::SassList(list) = value
        && is_single_item_list(list)
    {
        write_top_level_value(&list.elements[0], ctx, f);
        value::write_group_comma(list_comma_start(list, 0), f);
        return;
    }
    // `paren_break` only applies to a paren group that IS the whole value,
    // not to parens nested inside lists.
    let list_ctx = ValueContext { paren_break: false, ..ctx };
    if let Some(groups) = comma_groups(value) {
        let ends_with_comma = groups.last().is_some_and(|(_, comma)| comma.is_some());
        let keep_trailing_comma = ends_with_comma
            && matches!(value, ComponentValue::SassList(_))
            && (groups.len() == 1 || ctx.is_custom_property());
        let force_hard_line = groups_break_hard(&groups, to_span(value.span()), list_ctx, f);
        value::write_value_groups(&groups, list_ctx, force_hard_line, keep_trailing_comma, f);
        return;
    }
    match value {
        ComponentValue::SassList(list) => value::write_comma_group(list.elements, list_ctx, f),
        ComponentValue::LessList(list) => value::write_comma_group(list.elements, list_ctx, f),
        _ => value::write_comma_group(std::slice::from_ref(value), ctx, f),
    }
}

/// [`write_top_level_value`] for a value that owns its leading comments
/// (`k: /* c */ v`, `@include m( // c\n 1)`), the [`value::write_list_element`] of this level.
pub(super) fn write_top_level_list_element<'a>(
    value: &ComponentValue<'a>,
    ctx: ValueContext<'a>,
    f: &mut CssFormatter<'_, 'a>,
) {
    value::flush_value_comments(value.span().start, f);
    write_top_level_value(value, ctx, f);
}

/// A paren-delimited map/list value or key: hugs the colon and carries
/// its own break layout (Prettier's `value-paren_group` checks).
pub(super) fn is_paren_block(value: &ComponentValue<'_>) -> bool {
    matches!(value, ComponentValue::SassMap(_) | ComponentValue::SassParenthesizedExpression(_))
}

fn breaks_in_a_map(value: &ComponentValue<'_>) -> bool {
    match value {
        ComponentValue::SassMap(map) => !map.items.is_empty(),
        ComponentValue::SassParenthesizedExpression(paren) => {
            matches!(
                *paren.expr,
                ComponentValue::SassList(_) | ComponentValue::SassBinaryExpression(_)
            )
        }
        _ => false,
    }
}

fn is_paren_operation(value: &ComponentValue<'_>) -> bool {
    let ComponentValue::SassParenthesizedExpression(paren) = value else {
        return false;
    };
    match &*paren.expr {
        ComponentValue::SassBinaryExpression(_) => true,
        ComponentValue::SassList(list) => list.elements.len() > 1,
        _ => false,
    }
}

fn is_single_node_key(key: &ComponentValue<'_>, source: SourceText<'_>) -> bool {
    let text = source.text_for(&to_span(key.span()));
    let has_sign = text.starts_with(['-', '+']) && !text.starts_with("--");
    let has_parts = matches!(
        key,
        ComponentValue::SassUnaryExpression(_)
            | ComponentValue::SassBinaryExpression(_)
            | ComponentValue::SassList(_)
            | ComponentValue::InterpolableIdent(InterpolableIdent::SassInterpolated(_))
    );
    !has_sign && (!has_parts || value::is_one_word(text, crate::CssVariant::Scss))
}

fn indents_block_value(key: &ComponentValue<'_>, f: &CssFormatter<'_, '_>) -> bool {
    f.context().in_control_directive().get() || !is_single_node_key(key, f.context().source_text())
}

fn map_value_ctx<'a>(value: &ComponentValue<'a>, ctx: ValueContext<'a>) -> ValueContext<'a> {
    if ctx.decl_prop != Some("$") && matches!(value, ComponentValue::SassBinaryExpression(_)) {
        ValueContext { paren_break: false, map_break: false, ..ctx }
    } else {
        ctx
    }
}

fn write_inline_map_item<'a>(
    item: &SassMapItem<'a>,
    ctx: ValueContext<'a>,
    value_ctx: ValueContext<'a>,
    f: &mut CssFormatter<'_, 'a>,
) {
    value::flush_value_comments(item.key.span().start, f);
    let key = format_with(move |f: &mut CssFormatter<'_, 'a>| {
        value::write_component_value(&item.key, ctx, f);
    });
    if is_paren_block(&item.value) {
        write!(f, key);
        value::write_colon(item.colon_span.start, f);
        write!(f, space());
        let body = format_with(move |f: &mut CssFormatter<'_, 'a>| {
            value::write_list_element(&item.value, value_ctx, f);
        });
        if indents_block_value(&item.key, f) {
            write!(f, indent(&body));
        } else {
            write!(f, body);
        }
    } else {
        write_pair(&key, item.colon_span.start, &item.value, &[], value_ctx, f);
    }
}

/// `(key: value, ...)`: SCSS maps in map-item positions always break,
/// one item per line, with a trailing comma per the `trailingComma` option.
pub(super) fn write_sass_map<'a>(
    map: &SassMap<'a>,
    ctx: ValueContext<'a>,
    f: &mut CssFormatter<'_, 'a>,
) {
    if map.items.is_empty() {
        // A map with no items may still hold comments (`(\n  // c\n)`).
        // Keep them inside the parens instead of leaking them past `)` as a trailing declaration comment.
        // Block comments stay inline when they fit (`$map: (/* c */);`);
        // a `//` comment glues to the current line but forces the `)` onto its own line,
        // like Prettier's `lineSuffix` + `lineSuffixBoundary` (Prettier #18535).
        let r_paren = map.span().end.saturating_sub(1);
        let tail: Vec<comments::CssComment> = f.context().comments().take_before(r_paren).to_vec();
        if tail.is_empty() {
            write!(f, ["(", ")"]);
            return;
        }
        let body = format_with(move |f: &mut CssFormatter<'_, 'a>| {
            write!(f, soft_line_break());
            for (i, &comment) in tail.iter().enumerate() {
                if i > 0 && !tail[i - 1].inline {
                    write!(f, space());
                }
                write!(f, FormatCommentBeforeContent::new(comment, BlockCommentAfter::None));
            }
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
        return;
    }
    // Maps break only in "map item" positions
    // (`$var:` values, map item values, function arguments, Prettier's `isSCSSMapItemNode`).
    // In key position or elsewhere (e.g. `@each ... in (k: v)`) they stay inline.
    let is_keyed = map
        .items
        .first()
        .is_some_and(|item| is_single_node_key(&item.key, f.context().source_text()));
    let entry_ctx = if is_keyed {
        ValueContext { map_key: false, paren_break: true, map_break: true, ..ctx }
    } else {
        ValueContext {
            map_key: false,
            paren_break: false,
            map_break: ctx.decl_prop == Some("$"),
            ..ctx
        }
    };
    let item_ctx = move |item: &SassMapItem<'a>, f: &CssFormatter<'_, 'a>| {
        let ctx = map_value_ctx(&item.value, entry_ctx);
        if ctx.decl_prop == Some("$") || is_single_node_key(&item.key, f.context().source_text()) {
            ctx
        } else {
            ValueContext { paren_break: false, map_break: false, ..ctx }
        }
    };
    let breaks = ctx.map_break && (is_keyed || ctx.paren_break);
    if ctx.map_key || !breaks {
        let source = f.context().source_text();
        let body = format_with(move |f: &mut CssFormatter<'_, 'a>| {
            let has_operation = map
                .items
                .iter()
                .any(|item| item_ctx(item, f).paren_break && is_paren_operation(&item.value));
            if has_operation {
                write!(f, expand_parent());
            }
            write!(f, soft_line_break());
            for (i, item) in map.items.iter().enumerate() {
                if i > 0 {
                    value::write_group_comma(map.comma_spans.get(i - 1).map(|sp| sp.start), f);
                    // A blank line between items in the source is preserved
                    // (Prettier's isNextLineEmpty → hardline).
                    let prev_end = map.items[i - 1].span().end;
                    if comments::is_next_line_empty(source, prev_end) {
                        write!(f, empty_line());
                    } else {
                        write!(f, soft_line_break_or_space());
                    }
                }
                write_inline_map_item(item, ctx, item_ctx(item, f), f);
            }
            // Outside map-item positions (e.g. `@each ... in (k: v)`),
            // `isSCSSMapItemNode` is false → no trailing comma.
            let adds_trailing_comma = ctx.map_key && f.options().allow_trailing_comma();
            if adds_trailing_comma {
                write!(f, if_group_breaks(&text(",")));
            }
            let r_paren = map.span().end.saturating_sub(1);
            let last_comma = map.comma_spans.get(map.items.len() - 1).map_or(r_paren, |c| c.start);
            let has_comments = f.context().comments().iter_before(r_paren).next().is_some();
            let is_lone_item = map.items.len() == 1 && !is_keyed && !(ctx.in_args && has_comments);
            if is_lone_item && !adds_trailing_comma && last_comma < r_paren {
                let tail = f.context().comments().take_before(r_paren);
                let (before, after) = tail.split_at(tail.iter().take_while(|c| !c.inline).count());
                value::write_paren_tail_comments(before, true, f);
                write!(f, ",");
                value::write_paren_tail_comments(after, true, f);
                return;
            }
            let has_comment_after_comma = !adds_trailing_comma && {
                let mut after_comma = f
                    .context()
                    .comments()
                    .iter_before(r_paren)
                    .skip_while(|c| c.span.start < last_comma);
                after_comma.next().is_some() && (ctx.in_args || after_comma.next().is_some())
            };
            if has_comment_after_comma {
                write!(f, [",", soft_line_break_or_space()]);
            }
            value::flush_paren_tail_comments(r_paren, !has_comment_after_comma, f);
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
        return;
    }
    let r_paren = map.span().end.saturating_sub(1);
    let body = format_with(move |f: &mut CssFormatter<'_, 'a>| {
        write!(f, hard_line_break());
        let source = f.context().source_text();
        for (i, item) in map.items.iter().enumerate() {
            if i > 0 {
                value::write_group_comma(map.comma_spans.get(i - 1).map(|sp| sp.start), f);
                write!(f, hard_line_break());
                // Preserve one blank line between items
                let prev_end = map.items[i - 1].span().end;
                if comments::is_next_line_empty(source, prev_end) {
                    write!(f, empty_line());
                }
            }
            let key_ctx =
                ValueContext { map_key: true, paren_break: false, map_break: false, ..ctx };
            let val_ctx = item_ctx(item, f);
            // Nested maps / paren lists hug the colon (`key: (`);
            // the pair never breaks after the colon (Prettier dedents these).
            let value_is_block = is_paren_block(&item.value);

            // Block comments between items join what follows them when it fits on their line
            // (Prettier's fill); `//` comments end their line.
            let comments = f.context().comments().take_before(item.span().start);
            let pair = format_with(move |f: &mut CssFormatter<'_, 'a>| {
                let key_is_block = is_paren_block(&item.key);
                let value_leads_with_block = !key_is_block && leads_with_paren_block(&item.value);
                // Block keys never break before their value (`): "v",`), nor do block values
                if key_is_block || value_is_block || value_leads_with_block {
                    value::write_component_value(&item.key, key_ctx, f);
                    value::write_colon(item.colon_span.start, f);
                    write!(f, space());
                }
                if value_leads_with_block {
                    let body = format_with(move |f: &mut CssFormatter<'_, 'a>| {
                        write_top_level_list_element(&item.value, val_ctx, f);
                    });
                    write!(f, dedent(&body));
                } else if key_is_block && !value_is_block {
                    write_top_level_list_element(&item.value, val_ctx, f);
                } else if value_is_block {
                    let body = format_with(move |f: &mut CssFormatter<'_, 'a>| {
                        write_top_level_list_element(&item.value, val_ctx, f);
                    });
                    // Prettier's dedent applies only when the pair doc is a plain `group(indent(fill))`;
                    // a paren/map KEY changes that shape, so it keeps the pair's indent on the value.
                    // NOTE: one more dedent skip is deliberately NOT matched here (a known divergence):
                    // - LEADING COMMENT (also changes the doc shape; trivia must not change layout)
                    if key_is_block || indents_block_value(&item.key, f) {
                        write!(f, indent(&body));
                    } else {
                        write!(f, body);
                    }
                } else {
                    let key = format_with(move |f: &mut CssFormatter<'_, 'a>| {
                        value::write_component_value(&item.key, key_ctx, f);
                    });
                    write_pair(&key, item.colon_span.start, &item.value, &[], val_ctx, f);
                }
            });
            if comments.is_empty() {
                write!(f, pair);
                continue;
            }
            let print_width = usize::from(f.options().line_width.value());
            let mut filler = f.fill();
            let mut separator = Separator::Line;
            for (i, &comment) in comments.iter().enumerate() {
                let content = format_with(move |f| comments::write_comment_text(comment, f));
                write_filled(separator, &content, &mut filler);
                let next = comments.get(i + 1).map_or(to_span(item.span()), |next| next.span);
                separator = if comment.inline {
                    Separator::Hard
                } else if !source.text_for(&comment.span).contains('\n') {
                    Separator::Line
                } else if joins_line(comment.span, next, print_width, source) {
                    Separator::Space
                } else {
                    Separator::Hard
                };
            }
            if breaks_in_a_map(&item.value) {
                separator = Separator::Hard;
            }
            write_filled(separator, &pair, &mut filler);
            filler.finish();
        }
        let comma = map.comma_spans.get(map.items.len() - 1).map(|sp| sp.start);
        write_broken_tail(comma, r_paren, !ctx.in_args && !ctx.paren_break, f);
    });
    write!(f, group(&format_args!["(", indent(&body), hard_line_break(), ")"]));
}

/// Whether what follows a block comment of several lines stays on its last line:
/// Prettier measures the comment as one line.
fn joins_line(comment: Span, next: Span, print_width: usize, source: SourceText<'_>) -> bool {
    let line_start = source.as_str().get(..comment.start as usize).unwrap_or_default();
    let column = line_start.rsplit('\n').next().unwrap_or_default().chars().count();
    let text = source.text_for(&comment).chars().filter(|c| *c != '\n').count();
    let next = source.text_for(&next).split_whitespace().map(|word| word.chars().count() + 1);
    column + text + next.sum::<usize>() <= print_width
}

#[derive(Clone, Copy)]
enum Separator {
    Line,
    Space,
    Hard,
}

fn write_filled<'a>(
    separator: Separator,
    content: &dyn Format<'a, CssFormatContext<'a>>,
    filler: &mut FillBuilder<'_, '_, 'a, CssFormatContext<'a>>,
) {
    match separator {
        Separator::Line => filler.entry(&soft_line_break_or_space(), content),
        Separator::Space => filler.entry(&space(), content),
        Separator::Hard => filler.entry(&hard_line_break(), content),
    };
}

pub(super) fn write_broken_tail(
    source_comma: Option<u32>,
    r_paren: u32,
    outermost: bool,
    f: &mut CssFormatter<'_, '_>,
) {
    let trailing = f.options().allow_trailing_comma();
    let tail = f.context().comments().take_before(r_paren);
    let before_comma = tail.partition_point(|c| c.span.end <= source_comma.unwrap_or(r_paren));
    let trails_item = outermost && tail.len() == before_comma + 1;
    let attached = &tail[..if trails_item { tail.len() } else { before_comma }];
    let blocks = attached.iter().take_while(|c| !c.inline).count();
    for &comment in &attached[..blocks] {
        write!(f, space());
        comments::write_comment_text(comment, f);
    }
    if trailing {
        write!(f, ",");
    }
    let mut below = &tail[blocks..];
    let mut starts_line = false;
    if let Some((&comment, rest)) = below.split_first()
        && blocks < attached.len()
        && (outermost && rest.is_empty() || !trailing)
    {
        write!(f, [space(), FormatCommentBeforeContent::new(comment, BlockCommentAfter::None)]);
        below = rest;
        starts_line = true;
    }
    for (i, &comment) in below.iter().enumerate() {
        if !starts_line {
            if i == 0 {
                write!(f, hard_line_break());
            } else {
                write!(f, space());
            }
        }
        write!(f, FormatCommentBeforeContent::new(comment, BlockCommentAfter::None));
        starts_line = comment.inline;
    }
}

pub(super) fn leads_with_paren_block(value: &ComponentValue<'_>) -> bool {
    match value {
        ComponentValue::SassList(list) if list.comma_spans.is_none() => {
            list.elements.first().is_some_and(is_paren_block)
        }
        ComponentValue::SassBinaryExpression(binary) => {
            is_paren_block(&binary.left) || leads_with_paren_block(&binary.left)
        }
        _ => false,
    }
}

/// Space- or comma-separated SCSS list in a nested position.
pub(super) fn write_sass_list<'a>(
    list: &SassList<'a>,
    ctx: ValueContext<'a>,
    f: &mut CssFormatter<'_, 'a>,
) {
    if list.comma_spans.is_some() {
        let keep_trailing_comma = is_single_item_list(list);
        let body = format_with(move |f: &mut CssFormatter<'_, 'a>| {
            let source = f.context().source_text();
            let own_line: Vec<Span> = f
                .context()
                .comments()
                .iter_before(list.span.end)
                .filter(|c| c.inline && value::comment_is_own_line(**c, source))
                .map(|c| c.span)
                .collect();
            let mut filler = f.fill();
            for (i, el) in list.elements.iter().enumerate() {
                let is_last = i + 1 == list.elements.len();
                let content = format_with(move |f: &mut CssFormatter<'_, 'a>| {
                    value::write_list_element(el, ctx, f);
                    if !is_last || keep_trailing_comma {
                        value::write_group_comma(list_comma_start(list, i), f);
                    }
                });
                let prev_end =
                    i.checked_sub(1).and_then(|p| list.elements.get(p)).map(|prev| prev.span().end);
                let starts_line = prev_end.is_some_and(|prev_end| {
                    own_line.iter().any(|c| c.start >= prev_end && c.end <= el.span().start)
                });
                if starts_line {
                    filler.entry(&hard_line_break(), &content);
                } else {
                    filler.entry(&soft_line_break_or_space(), &content);
                }
            }
            filler.finish();
        });
        write!(f, group(&indent(&body)));
    } else {
        value::write_comma_group(list.elements, ctx, f);
    }
}

/// `@each $key, $value in $expr`: printed as one flat comma list
/// (`$k, $v in (a), (b), (c)`), filling and indenting like a value.
pub(super) fn write_sass_each<'a>(each: &SassEach<'a>, f: &mut CssFormatter<'_, 'a>) {
    let in_span = each.in_span;
    let in_tight = is_glued(in_span, each.expr.span());

    // Comma-list expr: the first element joins the `... in` entry,
    // the rest are separate fill entries (mirrors postcss's flat comma groups).
    let (expr_elements, expr_comma_spans): (&[ComponentValue<'a>], _) = match &each.expr {
        ComponentValue::SassList(list) if list.comma_spans.is_some() => {
            (list.elements, list.comma_spans)
        }
        expr => (std::slice::from_ref(expr), None),
    };
    let expr_comma_start =
        move |i: usize| expr_comma_spans.and_then(|s| s.get(i)).map(|sp| sp.start);

    let body = format_with(move |f: &mut CssFormatter<'_, 'a>| {
        let mut filler = f.fill();
        let last_binding = each.bindings.len() - 1;
        for (i, binding) in each.bindings.iter().enumerate() {
            let span = to_span(binding.span());
            let is_last = i == last_binding;
            let content = format_with(move |f: &mut CssFormatter<'_, 'a>| {
                if is_last {
                    // `$binding in expr`: breakable before `in`,
                    // with the continuation indented one level deeper.
                    let tail = format_with(move |f: &mut CssFormatter<'_, 'a>| {
                        let mut inner = f.fill();
                        let binding = format_with(move |f: &mut CssFormatter<'_, 'a>| {
                            value::write_text_with_leading_comments(span, f);
                            value::flush_trailing_value_comments(in_span.start, f);
                        });
                        let in_expr = format_with(move |f: &mut CssFormatter<'_, 'a>| {
                            write!(f, "in");
                            if !in_tight {
                                write!(f, " ");
                            }
                            value::write_list_element(
                                &expr_elements[0],
                                ValueContext::default(),
                                f,
                            );
                            if expr_elements.len() > 1 {
                                value::write_group_comma(expr_comma_start(0), f);
                            }
                        });
                        inner.entry(&soft_line_break_or_space(), &binding);
                        if span.end == in_span.start {
                            // `in` fused to the binding in the source
                            inner.entry(&format_with(|_| {}), &in_expr);
                        } else {
                            inner.entry(&soft_line_break_or_space(), &in_expr);
                        }
                        inner.finish();
                    });
                    write!(f, group(&indent(&tail)));
                } else {
                    value::write_text_with_leading_comments(span, f);
                    value::write_group_comma(each.comma_spans.get(i).map(|sp| sp.start), f);
                }
            });
            filler.entry(&soft_line_break_or_space(), &content);
        }
        for (i, el) in expr_elements.iter().enumerate().skip(1) {
            let is_last = i + 1 == expr_elements.len();
            let content = format_with(move |f: &mut CssFormatter<'_, 'a>| {
                value::write_list_element(el, ValueContext::default(), f);
                if !is_last {
                    value::write_group_comma(expr_comma_start(i), f);
                }
            });
            filler.entry(&soft_line_break_or_space(), &content);
        }
        filler.finish();
    });
    write!(f, group(&indent(&body)));
}

/// `@for $i from <start> to|through <end>`
pub(super) fn write_sass_for<'a>(sass_for: &SassFor<'a>, f: &mut CssFormatter<'_, 'a>) {
    let source = f.context().source_text();
    let binding_span = to_span(sass_for.binding.span());
    write!(f, text(source.text_for(&binding_span)));
    let range = format_with(move |f: &mut CssFormatter<'_, 'a>| {
        value::flush_trailing_value_comments(sass_for.from_span.start, f);
        write!(f, [space(), "from", space()]);
        value::write_list_element(&sass_for.start, ValueContext::default(), f);
        value::flush_trailing_value_comments(sass_for.boundary.span.start, f);
        match sass_for.boundary.kind {
            SassForBoundaryKind::Inclusive => write!(f, [space(), "through", space()]),
            SassForBoundaryKind::Exclusive => write!(f, [space(), "to", space()]),
        }
        value::write_list_element(&sass_for.end, ValueContext::default(), f);
    });
    write!(f, indent(&range));
}

/// `@mixin name($params...)`
pub(super) fn write_sass_mixin<'a>(mixin: &SassMixin<'a>, f: &mut CssFormatter<'_, 'a>) {
    let source = f.context().source_text();
    let name_span = to_span(mixin.name.span());
    write!(f, text(source.text_for(&name_span)));
    if let Some(parameters) = &mixin.parameters {
        write_sass_parameters(parameters, f);
    }
}

/// `@function name($params...)`
pub(super) fn write_sass_function<'a>(function: &SassFunction<'a>, f: &mut CssFormatter<'_, 'a>) {
    let source = f.context().source_text();
    let name_span = to_span(function.name.span());
    write!(f, text(source.text_for(&name_span)));
    write_sass_parameters(&function.parameters, f);
}

fn write_sass_parameters<'a>(parameters: &SassParameters<'a>, f: &mut CssFormatter<'_, 'a>) {
    let comma_start = |i: usize| parameters.comma_spans.get(i).map(|sp| sp.start);
    let r_paren = parameters.span.end.saturating_sub(1);
    let is_keyed = parameters.params.first().is_some_and(|param| param.default_value.is_some());
    let default_ctx =
        ValueContext { paren_break: is_keyed, map_break: is_keyed, ..ValueContext::default() };
    let body = format_with(move |f: &mut CssFormatter<'_, 'a>| {
        write!(f, soft_line_break());
        for (i, param) in parameters.params.iter().enumerate() {
            if i > 0 {
                value::write_group_comma(comma_start(i - 1), f);
                let previous = &parameters.params[i - 1];
                let source = f.context().source_text();
                if previous.default_value.is_some()
                    && comments::is_next_line_empty(source, previous.span.end)
                {
                    write!(f, empty_line());
                } else {
                    write!(f, soft_line_break_or_space());
                }
            }
            let name_span = to_span(param.name.span());
            value::flush_value_comments(name_span.start, f);
            let name = format_with(move |f: &mut CssFormatter<'_, 'a>| {
                value::write_verbatim(name_span, f);
            });
            if let Some(default) = &param.default_value {
                write_pair(&name, default.colon_span.start, &default.value, &[], default_ctx, f);
            } else {
                write!(f, name);
            }
        }
        if let Some(arbitrary) = &parameters.arbitrary_param {
            if !parameters.params.is_empty() {
                value::write_group_comma(comma_start(parameters.params.len() - 1), f);
                write!(f, soft_line_break_or_space());
            }
            value::write_text_with_leading_comments(to_span(arbitrary.name.span()), f);
            write!(f, "...");
        }
        let after_content = !parameters.params.is_empty() || parameters.arbitrary_param.is_some();
        value::flush_paren_tail_comments(r_paren, after_content, f);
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

/// `@include name(args...) [using (params)]`
pub(super) fn write_sass_include<'a>(include: &SassInclude<'a>, f: &mut CssFormatter<'_, 'a>) {
    let Some(content_params) = &include.content_block_params else {
        write_include_call(include, f);
        return;
    };
    let using_span = to_span(content_params.using_span);
    let params_start = content_params.params.span.start;
    let is_glued = using_span.end == params_start;
    let body = format_with(move |f: &mut CssFormatter<'_, 'a>| {
        let mut filler = f.fill();
        let call = format_with(move |f: &mut CssFormatter<'_, 'a>| write_include_call(include, f));
        filler.entry(&soft_line_break_or_space(), &call);
        let params = format_with(move |f: &mut CssFormatter<'_, 'a>| {
            value::flush_value_comments(params_start, f);
            write_sass_parameters(&content_params.params, f);
        });
        let using = format_with(move |f: &mut CssFormatter<'_, 'a>| {
            value::write_text_with_leading_comments(using_span, f);
            if is_glued {
                write!(f, params);
            }
        });
        filler.entry(&soft_line_break_or_space(), &using);
        if !is_glued {
            filler.entry(&soft_line_break_or_space(), &params);
        }
        filler.finish();
    });
    write!(f, group(&indent(&body)));
}

fn write_include_call<'a>(include: &SassInclude<'a>, f: &mut CssFormatter<'_, 'a>) {
    let source = f.context().source_text();
    let name_span = to_span(include.name.span());
    write!(f, text(source.text_for(&name_span)));
    if let Some(arguments) = &include.arguments {
        let args = arguments.args;
        let comma_spans = arguments.comma_spans;
        let r_paren = arguments.span.end.saturating_sub(1);
        // Same first-argument gate as `write_function` (which see), over typed args
        let first_arg_is_kw =
            args.first().is_some_and(|a| matches!(a, ComponentValue::SassKeywordArgument(_)));
        let body = format_with(move |f: &mut CssFormatter<'_, 'a>| {
            let source = f.context().source_text();
            write!(f, soft_line_break());
            for (i, arg) in args.iter().enumerate() {
                if i > 0 {
                    value::write_group_comma(comma_spans.get(i - 1).map(|sp| sp.start), f);
                    // Preserve a blank line, but only after a multi-part argument
                    // (Prettier checks `value-comma_group`s only).
                    let prev = &args[i - 1];
                    let prev_is_group = matches!(
                        prev,
                        ComponentValue::SassKeywordArgument(_) | ComponentValue::SassList(_)
                    );
                    let prev_end = prev.span().end;
                    if prev_is_group && comments::is_next_line_empty(source, prev_end) {
                        write!(f, empty_line());
                    } else {
                        write!(f, soft_line_break_or_space());
                    }
                }
                let is_kw = matches!(arg, ComponentValue::SassKeywordArgument(_));
                let arg_ctx = ValueContext {
                    map_break: (first_arg_is_kw || !is_kw)
                        && !value::is_compound_argument(std::slice::from_ref(arg)),
                    in_args: true,
                    paren_break: first_arg_is_kw && is_kw,
                    ..ValueContext::default()
                };
                let content = format_with(move |f: &mut CssFormatter<'_, 'a>| {
                    write_top_level_list_element(arg, arg_ctx, f);
                });
                if value::is_signed_function(arg, source) {
                    write!(f, indent(&content));
                } else {
                    write!(f, content);
                }
            }
            let after_content = !args.is_empty();
            value::flush_paren_tail_comments(r_paren, after_content, f);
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
}

/// `@if cond { } @else if cond { } @else { }`
pub(super) fn write_sass_if_at_rule<'a>(if_rule: &SassIfAtRule<'a>, f: &mut CssFormatter<'_, 'a>) {
    let was = f.context().in_at_rule().replace(true);
    let was_control = f.context().in_control_directive().replace(true);
    write!(f, ["@if", space()]);
    let block = &if_rule.if_clause.block;
    write_control_condition(&if_rule.if_clause.condition, block.span.start, f);
    statement::write_block(block, f);
    let mut block_end = block.span.end;
    for (clause, else_span) in if_rule.else_if_clauses.iter().zip(if_rule.else_spans) {
        write_else_join(block_end, else_span.start, f);
        write!(f, space());
        let source = f.context().source_text();
        let mut if_start = else_span.end;
        while let Some(comment) = f.context().comments().peek()
            && source.bytes_range(if_start, comment.span.start).trim_ascii().is_empty()
        {
            f.context().comments().take_before(comment.span.end);
            write!(f, FormatCommentBeforeContent::new(comment, BlockCommentAfter::Space));
            if_start = comment.span.end;
        }
        block_end = clause.block.span.end;
        let calls_if = source.bytes_range(if_start, clause.condition.span().start).trim_ascii()
            == b"if"
            && source.bytes_range(0, clause.condition.span().start).ends_with(b"if");
        // `if` is a value word in postcss, so the condition may break after it
        write_condition_chain(Some(calls_if), &clause.condition, Some(clause.block.span.start), f);
        statement::write_block(&clause.block, f);
    }
    if let Some(else_block) = &if_rule.else_clause {
        let block_start = else_block.span.start;
        let else_span =
            if_rule.else_spans.last().map_or(Span::empty(block_start), |&sp| to_span(sp));
        write_else_join(block_end, else_span.start, f);
        value::write_comments_before_block(else_span.end, block_start, f);
        write!(f, space());
        statement::write_block(else_block, f);
    }
    f.context().in_at_rule().set(was);
    f.context().in_control_directive().set(was_control);
}

/// `} @else`: comments between them break the join; each keeps its line
/// (`} /* c */` stays on the brace line, an own-line comment stays own-line).
/// `else_start` (the keyword) bounds the take, so a comment after it leads the condition
/// (`@else if /* c */ $b`) instead.
fn write_else_join(block_end: u32, else_start: u32, f: &mut CssFormatter<'_, '_>) {
    let source = f.context().source_text();
    let between = f.context().comments().take_before(else_start);
    let write_separator = |from: u32, to: u32, f: &mut CssFormatter<'_, '_>| {
        let gap = comments::classify_gap(source.bytes_range(from, to));
        comments::write_statement_separator(gap, false, f);
    };
    let mut prev_end = block_end;
    for &comment in between {
        if value::comment_is_own_line(comment, source) {
            write_separator(prev_end, comment.span.start, f);
        } else {
            write!(f, space());
        }
        write!(f, FormatCommentBeforeContent::new(comment, BlockCommentAfter::None));
        prev_end = comment.span.end;
    }
    if between.is_empty() {
        write!(f, space());
    } else {
        write_separator(prev_end, else_start, f);
    }
    write!(f, "@else");
}

/// Control-directive condition followed by a breakable gap before `{`
/// (Prettier wraps the value + line in a group, without extra indent).
/// A fully parenthesized condition keeps `{` on the `)` line.
pub(super) fn write_control_condition<'a>(
    condition: &ComponentValue<'a>,
    block_start: u32,
    f: &mut CssFormatter<'_, 'a>,
) {
    if matches!(condition, ComponentValue::SassParenthesizedExpression(_)) {
        value::flush_value_comments(condition.span().start, f);
        write_condition_operand(condition, f);
        value::write_comments_before_block(condition.span().end, block_start, f);
        write!(f, space());
        return;
    }
    if is_condition_chain(condition) && leading_not_operand(condition, f).is_none() {
        write_condition_chain(None, condition, Some(block_start), f);
        return;
    }
    let body = format_with(move |f: &mut CssFormatter<'_, 'a>| {
        if let Some(operand) = leading_not_operand(condition, f) {
            write!(f, "not");
            write_condition_operand(operand, f);
        } else {
            value::write_list_element(condition, ValueContext::default(), f);
        }
        value::write_comments_before_block(condition.span().end, block_start, f);
        write!(f, soft_line_break_or_space());
    });
    write!(f, group(&body));
}

pub(super) fn write_leading_expression<'a>(
    value: &ComponentValue<'a>,
    f: &mut CssFormatter<'_, 'a>,
) {
    if let Some(operand) = leading_not_operand(value, f) {
        write!(f, "not");
        value::write_component_value(operand, ValueContext::default(), f);
    } else {
        value::write_list_element(value, ValueContext::default(), f);
    }
}

fn leading_not_operand<'b, 'a>(
    value: &'b ComponentValue<'a>,
    f: &CssFormatter<'_, 'a>,
) -> Option<&'b ComponentValue<'a>> {
    let ComponentValue::SassUnaryExpression(unary) = value else {
        return None;
    };
    let operand = &*unary.expr;
    (matches!(unary.op.kind, SassUnaryOperatorKind::Not)
        && is_paren_block(operand)
        && f.context().comments().iter_before(operand.span().start).next().is_none())
    .then_some(operand)
}

fn is_condition_chain(value: &ComponentValue<'_>) -> bool {
    match value {
        ComponentValue::SassBinaryExpression(_) => true,
        ComponentValue::SassUnaryExpression(unary) => {
            matches!(unary.op.kind, SassUnaryOperatorKind::Not)
        }
        _ => false,
    }
}

fn write_condition_operand<'a>(value: &ComponentValue<'a>, f: &mut CssFormatter<'_, 'a>) {
    let ComponentValue::SassParenthesizedExpression(paren) = value else {
        value::write_component_value(value, ValueContext::default(), f);
        return;
    };
    if !is_condition_chain(&paren.expr) {
        value::write_component_value(value, ValueContext::default(), f);
        return;
    }
    let r_paren = paren.span().end.saturating_sub(1);
    let body = format_with(move |f: &mut CssFormatter<'_, 'a>| {
        write!(f, soft_line_break());
        write_condition_parts(None, &paren.expr, None, f);
        value::flush_paren_tail_comments(r_paren, true, f);
    });
    write!(f, group(&format_args!("(", indent(&body), soft_line_break(), ")")));
}

/// Operand-or-operator part of a flattened control-directive condition.
enum CondPart<'b, 'a> {
    Value(&'b ComponentValue<'a>),
    /// Operator/keyword raw text (`and`, `or`, `not`, `==`, `*`, ...).
    Op(oxc_css_parser::pos::Span, OpClass),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum OpClass {
    /// `and` / `or`
    Logical,
    Not,
    /// `==` / `!=` / `<` / `<=` / `>` / `>=`
    Comparison,
    Other,
}

fn flatten_condition<'b, 'a>(cond: &'b ComponentValue<'a>, out: &mut Vec<CondPart<'b, 'a>>) {
    match cond {
        ComponentValue::SassBinaryExpression(binary) => {
            flatten_condition(&binary.left, out);
            let class = match binary.op.kind {
                SassBinaryOperatorKind::And | SassBinaryOperatorKind::Or => OpClass::Logical,
                SassBinaryOperatorKind::EqualsEquals
                | SassBinaryOperatorKind::ExclamationEquals
                | SassBinaryOperatorKind::GreaterThan
                | SassBinaryOperatorKind::GreaterThanOrEqual
                | SassBinaryOperatorKind::LessThan
                | SassBinaryOperatorKind::LessThanOrEqual => OpClass::Comparison,
                _ => OpClass::Other,
            };
            out.push(CondPart::Op(binary.op.span, class));
            flatten_condition(&binary.right, out);
        }
        ComponentValue::SassUnaryExpression(unary)
            if matches!(unary.op.kind, SassUnaryOperatorKind::Not) =>
        {
            out.push(CondPart::Op(unary.op.span, OpClass::Not));
            flatten_condition(&unary.expr, out);
        }
        other => out.push(CondPart::Value(other)),
    }
}

/// Prettier's control-directive condition layout (`group(indent(parts))`, NOT a fill):
/// a space before every operator/keyword,
/// a breakable line after it — breaking is all-or-nothing.
/// With a logical keyword (`and` / `or` / `not`) in the chain, a comparison stays on one line
/// and the chain breaks at the keywords only (`$a == $b and⏎$c == $d`).
/// `else_if` holds how the condition follows `@else`: `Some(true)` for a glued `if(`.
pub(super) fn write_condition_chain<'a>(
    else_if: Option<bool>,
    condition: &ComponentValue<'a>,
    block_start: Option<u32>,
    f: &mut CssFormatter<'_, 'a>,
) {
    let body = format_with(move |f: &mut CssFormatter<'_, 'a>| {
        write_condition_parts(else_if, condition, block_start, f);
        write!(f, soft_line_break_or_space());
    });
    write!(f, group(&body));
}

fn write_condition_parts<'a>(
    else_if: Option<bool>,
    condition: &ComponentValue<'a>,
    block_start: Option<u32>,
    f: &mut CssFormatter<'_, 'a>,
) {
    let mut parts = Vec::new();
    flatten_condition(condition, &mut parts);
    let has_logical =
        parts.iter().any(|p| matches!(p, CondPart::Op(_, OpClass::Logical | OpClass::Not)));
    let part_span = |p: &CondPart<'_, 'a>| match p {
        CondPart::Op(span, _) => *span,
        CondPart::Value(v) => v.span(),
    };
    // `glued[i]`: no gap before `parts[i]`
    let mut glued: Vec<bool> = (0..parts.len())
        .map(|i| i > 0 && is_glued(part_span(&parts[i - 1]), part_span(&parts[i])))
        .collect();
    let source = f.context().source_text();
    for (i, window) in parts.windows(2).enumerate() {
        if let [CondPart::Op(span, OpClass::Not), CondPart::Value(operand)] = window {
            glued[i + 1] = value::calls_not(*span, operand, source);
        }
    }
    for (i, window) in parts.windows(3).enumerate() {
        if let [CondPart::Value(left), CondPart::Op(span, _), CondPart::Value(right)] = window {
            let (before, after) = value::sass_operator_gaps(left, to_span(*span), right, source);
            glued[i + 1] = !before;
            glued[i + 2] = !after;
        }
        if let [CondPart::Value(_), CondPart::Op(..), CondPart::Op(_, OpClass::Not)] = window {
            glued[i + 1] = false;
            glued[i + 2] = false;
        }
    }
    let parts_ref = &parts;
    let inner = format_with(move |f: &mut CssFormatter<'_, 'a>| {
        if let Some(calls_if) = else_if {
            write!(f, "if");
            // Separator to the first part: space when it's an operator
            if matches!(parts_ref.first(), Some(CondPart::Op(..))) {
                write!(f, space());
            } else if !calls_if {
                write!(f, soft_line_break_or_space());
            }
        }
        for (i, part) in parts_ref.iter().enumerate() {
            if i > 0 && !glued[i] {
                let after_comparison =
                    has_logical && matches!(parts_ref[i - 1], CondPart::Op(_, OpClass::Comparison));
                let is_operator = match part {
                    CondPart::Op(_, OpClass::Not) => {
                        matches!(parts_ref[i - 1], CondPart::Op(_, OpClass::Logical))
                            && !glued.get(i + 1).copied().unwrap_or_default()
                    }
                    CondPart::Op(..) => true,
                    CondPart::Value(_) => false,
                };
                if is_operator || after_comparison {
                    write!(f, space());
                } else {
                    write!(f, soft_line_break_or_space());
                }
            }
            // Each part owns its leading comments, or they would leak into the block
            match part {
                CondPart::Op(span, _) => value::write_text_with_leading_comments(to_span(*span), f),
                CondPart::Value(v) => {
                    value::flush_value_comments(v.span().start, f);
                    write_condition_operand(v, f);
                }
            }
        }
    });
    let before_line_comment = block_start.is_some_and(|block_start| {
        f.context().comments().iter_before(block_start).any(|comment| comment.inline)
    });
    if before_line_comment {
        write!(f, indent(&inner));
    } else {
        write!(f, group(&indent(&inner)));
    }
    if let Some(block_start) = block_start {
        value::write_comments_before_block(condition.span().end, block_start, f);
    }
}

/// `@use "path" as ns with (...)`.
///
/// The prelude head is ONE fill — `path`, `as`, `ns` are its chunks —
/// so an overflow breaks at the token seams with a +2 continuation.
/// Prettier reaches the same break points through its generic params path
/// (the whole params string is a comma list of `line`-joined words in a fill);
/// pending comments before a token glue to that token's chunk.
pub(super) fn write_sass_use<'a>(sass_use: &SassUse<'a>, f: &mut CssFormatter<'_, 'a>) {
    let body = format_with(move |f: &mut CssFormatter<'_, 'a>| {
        let comments = sass_use
            .namespace
            .as_ref()
            .map_or(&[][..], |namespace| f.context().comments().take_before(namespace.span.end));
        let source = f.context().source_text();
        let mut filler = f.fill();
        let path = format_with(move |f: &mut CssFormatter<'_, 'a>| {
            write_module_path(&sass_use.path, f);
        });
        filler.entry(&soft_line_break_or_space(), &path);
        if let Some(namespace) = &sass_use.namespace {
            let before = comments.partition_point(|c| c.span.start < namespace.as_span.start);
            let (before, after) = comments.split_at(before);
            match &namespace.kind {
                SassUseNamespaceKind::Unnamed(_) if after.is_empty() => {
                    write_word(before, "as *", &mut filler);
                }
                SassUseNamespaceKind::Unnamed(_) => {
                    write_word(before, "as", &mut filler);
                    write_word(after, "*", &mut filler);
                }
                SassUseNamespaceKind::Named(ident) => {
                    let name = source.text_for(&to_span(ident.span()));
                    write_word(before, "as", &mut filler);
                    write_word(after, name, &mut filler);
                }
            }
        }
        write_with_keyword(sass_use.config.as_ref(), &mut filler);
        filler.finish();
    });
    write!(f, group(&indent(&body)));
    if let Some(config) = &sass_use.config {
        write_sass_module_config(config, f);
    }
}

/// `@forward "path" as p-* show a, b with (...)`.
///
/// Same fill-of-chunks head as [`write_sass_use`]; each member carries its `,`
/// glued so a break lands after the comma, and same-line comments before a `,`
/// stay glued to their member.
pub(super) fn write_sass_forward<'a>(forward: &SassForward<'a>, f: &mut CssFormatter<'_, 'a>) {
    let is_list =
        forward.visibility.as_ref().is_some_and(|visibility| visibility.members.len() > 1);
    let head = format_with(move |f: &mut CssFormatter<'_, 'a>| {
        let mut filler = f.fill();
        let path = format_with(move |f: &mut CssFormatter<'_, 'a>| {
            write_module_path(&forward.path, f);
        });
        filler.entry(&soft_line_break_or_space(), &path);
        if let Some(prefix) = &forward.prefix {
            let as_kw = format_with(move |f: &mut CssFormatter<'_, 'a>| {
                value::flush_value_comments(prefix.as_span.start, f);
                write!(f, "as");
            });
            filler.entry(&soft_line_break_or_space(), &as_kw);
            let name = format_with(move |f: &mut CssFormatter<'_, 'a>| {
                value::write_text_with_leading_comments(to_span(prefix.name.span()), f);
                write!(f, "*");
            });
            filler.entry(&soft_line_break_or_space(), &name);
        }
        if let Some(visibility) = &forward.visibility {
            let keyword = format_with(move |f: &mut CssFormatter<'_, 'a>| {
                value::flush_value_comments(visibility.modifier.span.start, f);
                match visibility.modifier.kind {
                    SassForwardVisibilityModifierKind::Show => write!(f, "show"),
                    SassForwardVisibilityModifierKind::Hide => write!(f, "hide"),
                }
            });
            filler.entry(&soft_line_break_or_space(), &keyword);
            let first = format_with(move |f: &mut CssFormatter<'_, 'a>| {
                write_forward_member(visibility, 0, f);
            });
            filler.entry(&soft_line_break_or_space(), &first);
        }
        if !is_list {
            write_with_keyword(forward.config.as_ref(), &mut filler);
        }
        filler.finish();
    });
    match &forward.visibility {
        Some(visibility) if is_list => {
            let list = format_with(move |f: &mut CssFormatter<'_, 'a>| {
                let mut filler = f.fill();
                filler.entry(&soft_line_break_or_space(), &group(&indent(&head)));
                let last = visibility.members.len() - 1;
                for i in 1..=last {
                    let member = format_with(move |f: &mut CssFormatter<'_, 'a>| {
                        write_forward_member(visibility, i, f);
                        if i == last
                            && let Some(config) = &forward.config
                        {
                            write!(f, space());
                            value::flush_value_comments(config.with_span.start, f);
                            write!(f, "with");
                            write_sass_module_config(config, f);
                        }
                    });
                    filler.entry(&soft_line_break_or_space(), &group(&member));
                }
                filler.finish();
            });
            write!(f, group(&indent(&list)));
        }
        _ => {
            write!(f, group(&indent(&head)));
            if let Some(config) = &forward.config {
                write_sass_module_config(config, f);
            }
        }
    }
}

fn write_forward_member<'a>(
    visibility: &SassForwardVisibility<'a>,
    i: usize,
    f: &mut CssFormatter<'_, 'a>,
) {
    if let Some(member) = visibility.members.get(i) {
        value::write_text_with_leading_comments(to_span(member.span()), f);
    }
    if i + 1 < visibility.members.len() {
        value::write_group_comma(visibility.comma_spans.get(i).map(|comma| comma.start), f);
    }
}

/// A word of a module rule's head, with the comments before it as words of their own.
fn write_word<'a>(
    comments: &[comments::CssComment],
    word: &'a str,
    filler: &mut FillBuilder<'_, '_, 'a, CssFormatContext<'a>>,
) {
    let mut separator = Separator::Line;
    for &comment in comments {
        let content = format_with(move |f| comments::write_comment_text(comment, f));
        write_filled(separator, &content, filler);
        separator = if comment.inline { Separator::Hard } else { Separator::Line };
    }
    write_filled(separator, &text(word), filler);
}

fn write_with_keyword<'a>(
    config: Option<&SassModuleConfig<'a>>,
    filler: &mut FillBuilder<'_, '_, 'a, CssFormatContext<'a>>,
) {
    if let Some(config) = config {
        let keyword = format_with(move |f: &mut CssFormatter<'_, 'a>| {
            value::flush_value_comments(config.with_span.start, f);
            write!(f, "with");
        });
        filler.entry(&soft_line_break_or_space(), &keyword);
    }
}

/// Module path of `@use`/`@forward`: literal strings re-quote per the quote
/// option, interpolated paths stay verbatim.
fn write_module_path<'a>(path: &InterpolableStr<'a>, f: &mut CssFormatter<'_, 'a>) {
    if let InterpolableStr::Literal(str) = path {
        value::write_str(str, f);
    } else {
        value::write_verbatim(to_span(path.span()), f);
    }
}

/// `with ($var: value, ...)`:
/// configurations always break, one item per line, without a trailing comma.
///
/// Comments follow Prettier's comma-group handling:
/// - a leading `//` comment sits on its own line
/// - a leading block comment glues to its item
/// - a same-line trailing comment stays at the end of the item's line
/// - and a blank line after an item's comma is preserved
///
/// EXCEPT an own-line trailing comment, which keeps its own line
/// (consistent with the map printer; Prettier pulls it up: a known divergence).
fn write_sass_module_config<'a>(config: &SassModuleConfig<'a>, f: &mut CssFormatter<'_, 'a>) {
    let source = f.context().source_text();
    let head = format_with(move |f: &mut CssFormatter<'_, 'a>| {
        value::flush_trailing_value_comments(config.lparen_span.start, f);
        write!(f, [space(), "("]);
    });
    write!(f, indent(&head));
    let body = format_with(move |f: &mut CssFormatter<'_, 'a>| {
        write!(f, hard_line_break());
        for (i, item) in config.items.iter().enumerate() {
            let item_span = item.span;
            if i > 0 {
                // Prettier's `isNextLineEmpty` after an item:
                // a blank line after the comma survives, measured up to the next item or its first leading comment.
                let comma_end = config.comma_spans[i - 1].end;
                // Clamped: an own-line comment left pending by the previous
                // item's trailing flush can start BEFORE the comma.
                let next_start = f
                    .context()
                    .comments()
                    .iter_before(item_span.start)
                    .next()
                    .map_or(item_span.start, |c| c.span.start)
                    .max(comma_end);
                if comments::classify_gap(source.bytes_range(comma_end, next_start))
                    == comments::Gap::Blank
                {
                    write!(f, empty_line());
                } else {
                    write!(f, hard_line_break());
                }
            }
            // Leading comments: `//` on its own line, block glued inline
            value::flush_value_comments(item_span.start, f);
            let span = to_span(item.variable.span());
            let name = format_with(move |f: &mut CssFormatter<'_, 'a>| {
                write!(f, text(f.context().source_text().text_for(&span)));
            });
            // No first-argument gate here (cf. `write_function`):
            // config items are structurally always `$var: value` pairs, so the gate holds by construction.
            let item_ctx =
                ValueContext { paren_break: true, map_break: true, ..ValueContext::default() };
            let has_comma_list = matches!(
                &item.value,
                ComponentValue::SassList(list) if list.comma_spans.is_some()
            );
            if has_comma_list {
                write!(f, name);
                value::write_colon(item.colon_span.start, f);
                write!(f, space());
                write_top_level_list_element(&item.value, item_ctx, f);
                for flag in item.flags {
                    let span = to_span(flag.span());
                    value::flush_trailing_value_comments(span.start, f);
                    write!(f, space());
                    write!(f, text(source.text_for(&span)));
                }
            } else {
                write_pair(&name, item.colon_span.start, &item.value, item.flags, item_ctx, f);
            }
            if i + 1 < config.items.len() {
                value::write_group_comma(Some(config.comma_spans[i].start), f);
            } else {
                // Comments before `)` (past a trailing comma, which is dropped):
                // same-line ones glue to the last item, own-line ones keep their line.
                let bound = config.span.end;
                let mut prev_end =
                    write_same_line_trailing_comments(bound, f).unwrap_or(item_span.end);
                for &comment in f.context().comments().take_before(bound) {
                    comments::write_gap(source.bytes_range(prev_end, comment.span.start), f);
                    write!(f, FormatCommentBeforeContent::new(comment, BlockCommentAfter::None));
                    prev_end = comment.span.end;
                }
            }
        }
    });
    write!(f, [indent(&body), hard_line_break(), ")"]);
}

/// Emits pending SAME-LINE comments before `upper_bound` glued to the just-printed
/// content (`$a: 1 /* c */,`); an own-line comment stops the loop and stays pending.
/// Inline `//` comments ride a `line_suffix`,
/// so a following `,` lands before the comment text (Prettier prints `$a: 1, // c`).
/// Look-alike of `comments::write_trailing_same_line_comments`, minus its `expand_parent`:
/// the map/config bodies this serves already hard-break,
/// so propagating a break out of a still-flat head (`@use "a" /* c */ with (`) would be a behavior change.
/// Returns the end offset of the last emitted comment.
fn write_same_line_trailing_comments(
    upper_bound: u32,
    f: &mut CssFormatter<'_, '_>,
) -> Option<u32> {
    let mut last_end = None;
    while let Some(comment) = f.context().comments().peek() {
        if comment.span.end > upper_bound {
            break;
        }
        f.context().comments().take_before(comment.span.end);
        if comment.inline {
            write!(f, FormatLineCommentSuffix::new(comment).with_leading_space());
            return Some(comment.span.end);
        }
        write!(f, [space(), FormatCommentBeforeContent::new(comment, BlockCommentAfter::None)]);
        last_end = Some(comment.span.end);
    }
    last_end
}
