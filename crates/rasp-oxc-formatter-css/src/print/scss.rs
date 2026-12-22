//! SCSS-specific printing: variable declarations, maps, lists,
//! control directives, mixins/includes/functions, module system.

use oxc_css_parser::ast::{
    ComponentValue, InterpolableIdent, InterpolableStr, SassBinaryOperatorKind, SassEach, SassFor,
    SassForBoundaryKind, SassForward, SassForwardVisibilityModifierKind, SassFunction,
    SassIfAtRule, SassInclude, SassList, SassMap, SassMixin, SassModuleConfig, SassParameters,
    SassUnaryOperatorKind, SassUse, SassUseNamespaceKind, SassVariableDeclaration,
};
use oxc_formatter_core::{
    builders::{
        dedent, empty_line, group, hard_line_break, if_group_breaks, indent, soft_line_break,
        soft_line_break_or_space, space, text,
    },
    format_args, write,
};
use oxc_span::Span;

use crate::{
    comments::{self, BlockCommentAfter, FormatCommentBeforeContent, FormatLineCommentSuffix},
    format::to_span,
    print::{
        CssFormatter, format_with, is_glued, statement,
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
    let ctx = ValueContext { decl_prop: Some("$"), map_break: true, ..ValueContext::default() };
    write_top_level_value(&decl.value, ctx, f);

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
    let elements = match value {
        ComponentValue::SassList(list) if list.comma_spans.is_some() => list.elements,
        ComponentValue::LessList(list) if list.comma_spans.is_some() => list.elements,
        _ => return false,
    };
    if elements.len() < 2 || ctx.decl_prop.is_some_and(|p| p.starts_with("--")) {
        return false;
    }
    let value_span = value.span();
    let has_comments = f
        .context()
        .comments()
        .iter_before(value_span.end)
        .any(|c| c.span.start >= value_span.start);
    has_comments
        || elements.iter().enumerate().any(|(position, el)| {
            let group = match el {
                ComponentValue::SassList(inner) if inner.comma_spans.is_none() => inner.elements,
                ComponentValue::LessList(inner) if inner.comma_spans.is_none() => inner.elements,
                other => std::slice::from_ref(other),
            };
            value::comma_group_is_multi(group, position, f)
        })
}

/// A single `ComponentValue` in declaration-value position:
/// comma-separated `SassList`s get Prettier's top-level list layout
/// (one entry per line when any entry has multiple parts).
pub(super) fn write_top_level_value<'a>(
    value: &ComponentValue<'a>,
    ctx: ValueContext<'a>,
    f: &mut CssFormatter<'_, 'a>,
) {
    let (elements, comma_spans, keep_trailing_comma) = match value {
        ComponentValue::SassList(list) => (
            list.elements,
            list.comma_spans,
            is_single_item_list(list) && ctx.decl_prop != Some("$"),
        ),
        ComponentValue::LessList(list) => (list.elements, list.comma_spans, false),
        _ => {
            value::write_component_value(value, ctx, f);
            return;
        }
    };
    // `paren_break` only applies to a paren group that IS the whole value,
    // not to parens nested inside lists.
    let ctx = ValueContext { paren_break: false, ..ctx };
    if let Some(comma_spans) = comma_spans {
        // Each element paired with the comma that follows it (see `write_value_groups`)
        let groups: Vec<(&[ComponentValue<'a>], Option<u32>)> = elements
            .iter()
            .enumerate()
            .map(|(i, el)| {
                let group = match el {
                    ComponentValue::SassList(inner) if inner.comma_spans.is_none() => {
                        inner.elements
                    }
                    ComponentValue::LessList(inner) if inner.comma_spans.is_none() => {
                        inner.elements
                    }
                    other => std::slice::from_ref(other),
                };
                (group, comma_spans.get(i).map(|sp| sp.start))
            })
            .collect();
        let force_hard_line = top_level_value_breaks_hard(value, ctx, f);
        value::write_value_groups(&groups, ctx, force_hard_line, keep_trailing_comma, f);
    } else {
        value::write_comma_group(elements, ctx, f);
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
fn is_paren_block(value: &ComponentValue<'_>) -> bool {
    matches!(value, ComponentValue::SassMap(_) | ComponentValue::SassParenthesizedExpression(_))
}

fn is_computed_key(key: &ComponentValue<'_>) -> bool {
    matches!(
        key,
        ComponentValue::SassBinaryExpression(_)
            | ComponentValue::InterpolableIdent(InterpolableIdent::SassInterpolated(_))
    )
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
    if ctx.map_key || !ctx.map_break || is_computed_key(&map.items[0].key) {
        let source = f.context().source_text();
        let body = format_with(move |f: &mut CssFormatter<'_, 'a>| {
            write!(f, soft_line_break());
            for (i, item) in map.items.iter().enumerate() {
                if i > 0 {
                    value::write_group_comma(map.comma_spans.get(i - 1).map(|sp| sp.start), f);
                    // A blank line between items in the source is preserved
                    // (Prettier's isNextLineEmpty → hardline).
                    let prev_end = map.items[i - 1].span().end;
                    let start = item.span().start;
                    if comments::classify_gap(source.bytes_range(prev_end, start))
                        == comments::Gap::Blank
                    {
                        write!(f, empty_line());
                    } else {
                        write!(f, soft_line_break_or_space());
                    }
                }
                value::flush_value_comments(item.span().start, f);
                // `key: value` may break after the colon when too long
                let pair = format_with(move |f: &mut CssFormatter<'_, 'a>| {
                    let mut filler = f.fill();
                    let key = format_with(move |f: &mut CssFormatter<'_, 'a>| {
                        value::write_list_element(&item.key, ctx, f);
                        value::write_colon(item.colon_span.start, f);
                    });
                    let val = format_with(move |f: &mut CssFormatter<'_, 'a>| {
                        value::write_list_element(&item.value, ctx, f);
                    });
                    filler.entry(&soft_line_break_or_space(), &key);
                    filler.entry(&soft_line_break_or_space(), &val);
                    filler.finish();
                });
                write!(f, group(&indent(&pair)));
            }
            // Outside map-item positions (e.g. `@each ... in (k: v)`),
            // `isSCSSMapItemNode` is false → no trailing comma.
            if ctx.map_key && f.options().allow_trailing_comma() {
                write!(f, if_group_breaks(&text(",")));
            }
            value::flush_paren_tail_comments(map.span().end.saturating_sub(1), true, f);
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
                let item_start = item.span().start;
                let next_start = f
                    .context()
                    .comments()
                    .peek()
                    .map_or(item_start, |c| c.span.start.min(item_start));
                if comments::classify_gap(source.bytes_range(prev_end, next_start))
                    == comments::Gap::Blank
                {
                    write!(f, empty_line());
                }
            }
            let key_ctx =
                ValueContext { map_key: true, paren_break: false, map_break: false, ..ctx };
            let val_ctx =
                ValueContext { map_key: false, paren_break: true, map_break: true, ..ctx };
            // Nested maps / paren lists hug the colon (`key: (`);
            // the pair never breaks after the colon (Prettier dedents these).
            let value_is_block = is_paren_block(&item.value);

            // Comments between items:
            // block comments join the item when the pair fits on one line (Prettier's fill);
            // `//` comments and pairs that don't fit keep their own line.
            let item_start = item.span().start;
            let item_width = item.span().end - item_start;
            for &comment in f.context().comments().take_before(item_start) {
                let comment_width = comment.span.end - comment.span.start;
                let fits = !value_is_block
                    && u32::from(f.options().indent_width.value()) + comment_width + 2 + item_width
                        <= u32::from(f.options().line_width.value());
                let block_after =
                    if fits { BlockCommentAfter::Space } else { BlockCommentAfter::HardLine };
                write!(f, FormatCommentBeforeContent::new(comment, block_after));
            }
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
                // NOTE: two more dedent skips are deliberately NOT matched here (both known divergences):
                // - LEADING COMMENT (also changes the doc shape; trivia must not change layout)
                // - `@if`/`@each`/... ancestor (an explicit prettier#16607 crash-guard, not doc shape: SAME source, different indent per context)
                if key_is_block {
                    write!(f, indent(&body));
                } else {
                    write!(f, body);
                }
            } else {
                // `key: value` breaks after the colon when too long
                let pair = format_with(move |f: &mut CssFormatter<'_, 'a>| {
                    let mut filler = f.fill();
                    let key = format_with(move |f: &mut CssFormatter<'_, 'a>| {
                        // Paren/map keys cancel the pair indent (Prettier's `isKey` → dedent)
                        if key_is_block {
                            let inner = format_with(move |f: &mut CssFormatter<'_, 'a>| {
                                value::write_component_value(&item.key, key_ctx, f);
                            });
                            write!(f, dedent(&inner));
                        } else {
                            value::write_component_value(&item.key, key_ctx, f);
                        }
                        value::write_colon(item.colon_span.start, f);
                    });
                    let val = format_with(move |f: &mut CssFormatter<'_, 'a>| {
                        let value = format_with(move |f: &mut CssFormatter<'_, 'a>| {
                            write_top_level_list_element(&item.value, val_ctx, f);
                        });
                        value::write_after_colon(item.value.span().start, &value, f);
                    });
                    filler.entry(&soft_line_break_or_space(), &key);
                    filler.entry(&soft_line_break_or_space(), &val);
                    filler.finish();
                });
                write!(f, group(&indent(&pair)));
            }
        }
        let comma = map.comma_spans.get(map.items.len() - 1).map(|sp| sp.start);
        write_broken_tail(comma, r_paren, !ctx.in_args && !ctx.paren_break, f);
    });
    write!(f, group(&format_args!["(", indent(&body), hard_line_break(), ")"]));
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
    let body = format_with(move |f: &mut CssFormatter<'_, 'a>| {
        write!(f, soft_line_break());
        for (i, param) in parameters.params.iter().enumerate() {
            if i > 0 {
                value::write_group_comma(comma_start(i - 1), f);
                write!(f, soft_line_break_or_space());
            }
            value::write_text_with_leading_comments(to_span(param.name.span()), f);
            if let Some(default) = &param.default_value {
                value::write_colon(default.colon_span.start, f);
                write!(f, space());
                value::write_list_element(&default.value, ValueContext::default(), f);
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
                    let start = arg.span().start;
                    if prev_is_group
                        && comments::classify_gap(source.bytes_range(prev_end, start))
                            == comments::Gap::Blank
                    {
                        write!(f, empty_line());
                    } else {
                        write!(f, soft_line_break_or_space());
                    }
                }
                let arg_ctx = ValueContext {
                    map_break: !value::is_compound_argument(std::slice::from_ref(arg)),
                    in_args: true,
                    paren_break: first_arg_is_kw
                        && matches!(arg, ComponentValue::SassKeywordArgument(_)),
                    ..ValueContext::default()
                };
                write_top_level_list_element(arg, arg_ctx, f);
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
    if let Some(content_params) = &include.content_block_params {
        let head = format_with(move |f: &mut CssFormatter<'_, 'a>| {
            value::flush_trailing_value_comments(content_params.using_span.start, f);
            write!(f, [space(), "using"]);
            value::flush_trailing_value_comments(content_params.params.span.start, f);
            write!(f, space());
        });
        write!(f, indent(&head));
        write_sass_parameters(&content_params.params, f);
    }
}

/// `@if cond { } @else if cond { } @else { }`
pub(super) fn write_sass_if_at_rule<'a>(if_rule: &SassIfAtRule<'a>, f: &mut CssFormatter<'_, 'a>) {
    let was = f.context().in_at_rule().replace(true);
    write!(f, ["@if", space()]);
    let block = &if_rule.if_clause.block;
    write_control_condition(&if_rule.if_clause.condition, block.span.start, f);
    statement::write_block(block, f);
    for (clause, else_span) in if_rule.else_if_clauses.iter().zip(if_rule.else_spans) {
        write_else_join(else_span.start, f);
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
        // `if` is a value word in postcss, so the condition may break after it
        if matches!(clause.condition, ComponentValue::SassParenthesizedExpression(_)) {
            write!(f, ["if", space()]);
            write_control_condition(&clause.condition, clause.block.span.start, f);
        } else {
            write_condition_chain(Some("if"), &clause.condition, clause.block.span.start, f);
        }
        statement::write_block(&clause.block, f);
    }
    if let Some(else_block) = &if_rule.else_clause {
        let block_start = else_block.span.start;
        let else_span =
            if_rule.else_spans.last().map_or(Span::empty(block_start), |&sp| to_span(sp));
        write_else_join(else_span.start, f);
        value::write_comments_before_block(else_span.end, block_start, f);
        write!(f, space());
        statement::write_block(else_block, f);
    }
    f.context().in_at_rule().set(was);
}

/// `} @else`: comments between them break the join; each keeps its line
/// (`} /* c */` stays on the brace line, an own-line comment stays own-line).
/// `else_start` (the keyword) bounds the take, so a comment after it leads the condition
/// (`@else if /* c */ $b`) instead.
fn write_else_join(else_start: u32, f: &mut CssFormatter<'_, '_>) {
    let source = f.context().source_text();
    let between = f.context().comments().take_before(else_start);
    for &comment in between {
        if value::comment_is_own_line(comment, source) {
            write!(f, hard_line_break());
        } else {
            write!(f, space());
        }
        write!(f, FormatCommentBeforeContent::new(comment, BlockCommentAfter::None));
    }
    if between.is_empty() {
        write!(f, [space(), "@else"]);
    } else {
        write!(f, [hard_line_break(), "@else"]);
    }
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
        value::write_list_element(condition, ValueContext::default(), f);
        value::write_comments_before_block(condition.span().end, block_start, f);
        write!(f, space());
        return;
    }
    if matches!(condition, ComponentValue::SassBinaryExpression(_)) {
        write_condition_chain(None, condition, block_start, f);
        return;
    }
    let body = format_with(move |f: &mut CssFormatter<'_, 'a>| {
        value::write_list_element(condition, ValueContext::default(), f);
        value::write_comments_before_block(condition.span().end, block_start, f);
        write!(f, soft_line_break_or_space());
    });
    write!(f, group(&body));
}

/// Operand-or-operator part of a flattened control-directive condition.
enum CondPart<'b, 'a> {
    Value(&'b ComponentValue<'a>),
    /// Operator/keyword raw text (`and`, `or`, `not`, `==`, `*`, ...).
    Op(oxc_css_parser::pos::Span, OpClass),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum OpClass {
    /// `and` / `or` / `not`
    Logical,
    /// `==` / `!=` / `<` / `<=` / `>` / `>=`
    Comparison,
    /// `/`: glued on both sides or spaced on both (DIVERGENCES.md#slash-spacing)
    Division,
    Other,
}

fn flatten_condition<'b, 'a>(cond: &'b ComponentValue<'a>, out: &mut Vec<CondPart<'b, 'a>>) {
    match cond {
        ComponentValue::SassBinaryExpression(binary) => {
            flatten_condition(&binary.left, out);
            let class = match binary.op.kind {
                SassBinaryOperatorKind::And | SassBinaryOperatorKind::Or => OpClass::Logical,
                ref kind if value::is_comparison(kind) => OpClass::Comparison,
                SassBinaryOperatorKind::Division => OpClass::Division,
                _ => OpClass::Other,
            };
            out.push(CondPart::Op(binary.op.span, class));
            flatten_condition(&binary.right, out);
        }
        ComponentValue::SassUnaryExpression(unary)
            if matches!(unary.op.kind, SassUnaryOperatorKind::Not) =>
        {
            out.push(CondPart::Op(unary.op.span, OpClass::Logical));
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
fn write_condition_chain<'a>(
    prefix: Option<&'static str>,
    condition: &ComponentValue<'a>,
    block_start: u32,
    f: &mut CssFormatter<'_, 'a>,
) {
    let mut parts = Vec::new();
    flatten_condition(condition, &mut parts);
    let has_logical = parts.iter().any(|p| matches!(p, CondPart::Op(_, OpClass::Logical)));
    let part_span = |p: &CondPart<'_, 'a>| match p {
        CondPart::Op(span, _) => *span,
        CondPart::Value(v) => v.span(),
    };
    // `glued[i]`: no source gap before `parts[i]`.
    // Tokens glued in the source stay glued (postcss parses `$type==ocean` as ONE word and prints it verbatim);
    // a `/` takes both of its gaps together (DIVERGENCES.md#slash-spacing)
    let mut glued: Vec<bool> = (0..parts.len())
        .map(|i| i > 0 && is_glued(part_span(&parts[i - 1]), part_span(&parts[i])))
        .collect();
    let source = f.context().source_text();
    for i in 1..parts.len().saturating_sub(1) {
        match parts[i] {
            CondPart::Op(_, OpClass::Division) => {
                let [left, slash, right] = [i - 1, i, i + 1].map(|k| part_span(&parts[k]));
                let both = !value::is_slash_spaced(left, slash, right);
                glued[i] = both;
                glued[i + 1] = both;
            }
            // A `+` / `-` glued after a comment, an operator, takes a space after it (`1 /* c */ - 2`)
            CondPart::Op(span, _)
                if value::is_sign_glued_after_comment(
                    part_span(&parts[i - 1]).end,
                    to_span(span),
                    source,
                ) =>
            {
                glued[i + 1] = false;
            }
            CondPart::Op(span, _) if source.text_for(&to_span(span)) == "+" => {
                if let (CondPart::Value(left), CondPart::Value(right)) =
                    (&parts[i - 1], &parts[i + 1])
                    && value::is_plus_spaced(left, right)
                {
                    glued[i] = false;
                    glued[i + 1] = false;
                }
            }
            CondPart::Op(_, OpClass::Comparison) => {
                if let (CondPart::Value(left), CondPart::Value(right)) =
                    (&parts[i - 1], &parts[i + 1])
                {
                    glued[i] &= !value::ends_word(left);
                    glued[i + 1] &= !value::is_string(right);
                }
            }
            _ => {}
        }
    }
    let parts_ref = &parts;
    let inner = format_with(move |f: &mut CssFormatter<'_, 'a>| {
        if let Some(word) = prefix {
            write!(f, text(word));
            // Separator to the first part: space when it's an operator
            if let Some(CondPart::Op(..)) = parts_ref.first() {
                write!(f, space());
            } else {
                write!(f, soft_line_break_or_space());
            }
        }
        for (i, part) in parts_ref.iter().enumerate() {
            if i > 0 && !glued[i] {
                let after_comparison =
                    has_logical && matches!(parts_ref[i - 1], CondPart::Op(_, OpClass::Comparison));
                if matches!(part, CondPart::Op(..)) || after_comparison {
                    write!(f, space());
                } else {
                    write!(f, soft_line_break_or_space());
                }
            }
            // Each part owns its leading comments, or they would leak into the block
            match part {
                CondPart::Op(span, _) => value::write_text_with_leading_comments(to_span(*span), f),
                CondPart::Value(v) => {
                    value::write_list_element(v, ValueContext::default(), f);
                }
            }
        }
    });
    write!(
        f,
        group(&format_with(move |f: &mut CssFormatter<'_, 'a>| {
            write!(f, indent(&inner));
            value::write_comments_before_block(condition.span().end, block_start, f);
            write!(f, soft_line_break_or_space());
        }))
    );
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
        let mut filler = f.fill();
        let path = format_with(move |f: &mut CssFormatter<'_, 'a>| {
            write_module_path(&sass_use.path, f);
        });
        filler.entry(&soft_line_break_or_space(), &path);
        if let Some(namespace) = &sass_use.namespace {
            let as_kw = format_with(move |f: &mut CssFormatter<'_, 'a>| {
                value::flush_value_comments(namespace.as_span.start, f);
                write!(f, "as");
            });
            filler.entry(&soft_line_break_or_space(), &as_kw);
            let name = format_with(move |f: &mut CssFormatter<'_, 'a>| match &namespace.kind {
                SassUseNamespaceKind::Named(ident) => {
                    value::write_text_with_leading_comments(to_span(ident.span()), f);
                }
                SassUseNamespaceKind::Unnamed(star) => {
                    value::flush_value_comments(star.span.start, f);
                    write!(f, "*");
                }
            });
            filler.entry(&soft_line_break_or_space(), &name);
        }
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
    let body = format_with(move |f: &mut CssFormatter<'_, 'a>| {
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
            let members = visibility.members;
            for (i, member) in members.iter().enumerate() {
                let entry = format_with(move |f: &mut CssFormatter<'_, 'a>| {
                    value::write_text_with_leading_comments(to_span(member.span()), f);
                    if i + 1 < members.len() {
                        value::write_group_comma(Some(visibility.comma_spans[i].start), f);
                    }
                });
                filler.entry(&soft_line_break_or_space(), &entry);
            }
        }
        filler.finish();
    });
    write!(f, group(&indent(&body)));
    if let Some(config) = &forward.config {
        write_sass_module_config(config, f);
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
        value::flush_trailing_value_comments(config.with_span.start, f);
        write!(f, [space(), "with"]);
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
            write!(f, text(source.text_for(&span)));
            value::write_colon(item.colon_span.start, f);
            write!(f, space());
            // No first-argument gate here (cf. `write_function`):
            // config items are structurally always `$var: value` pairs, so the gate holds by construction.
            let item_ctx =
                ValueContext { paren_break: true, map_break: true, ..ValueContext::default() };
            write_top_level_list_element(&item.value, item_ctx, f);
            for flag in item.flags {
                let span = to_span(flag.span());
                value::flush_trailing_value_comments(span.start, f);
                write!(f, space());
                write!(f, text(source.text_for(&span)));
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
