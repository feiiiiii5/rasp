use oxc_css_parser::ast::{
    ComponentValue, SassBinaryOperatorKind, SassFlag, SassUnaryOperatorKind,
};
use oxc_formatter_core::{
    Format, SourceText,
    builders::{dedent, group, indent, soft_line_break_or_space, space, text},
    format_args, write,
};

use oxc_span::Span;

use crate::{
    context::CssFormatContext,
    format::to_span,
    print::{
        CssFormatter, format_with,
        scss::{is_paren_block, leads_with_paren_block},
        value::{self, ValueContext},
    },
};

#[derive(Clone, Copy, Default)]
pub(super) struct Frame<'h, 'a> {
    head: Option<&'h dyn Format<'a, CssFormatContext<'a>>>,
    flags: &'h [SassFlag<'a>],
}

impl<'a> Frame<'_, 'a> {
    pub fn write_head(self, f: &mut CssFormatter<'_, 'a>) {
        if let Some(head) = self.head {
            head.fmt(f);
        }
    }

    pub fn flag_entries(self) -> impl Iterator<Item = impl Format<'a, CssFormatContext<'a>>> {
        self.flags.iter().map(|flag| {
            let span = to_span(flag.span());
            format_with(move |f: &mut CssFormatter<'_, 'a>| {
                value::flush_value_comments(span.start, f);
                write!(f, text(f.context().source_text().text_for(&span)));
            })
        })
    }
}

pub(super) fn write_pair<'a>(
    key: &dyn Format<'a, CssFormatContext<'a>>,
    colon_start: u32,
    value: &ComponentValue<'a>,
    flags: &[SassFlag<'a>],
    ctx: ValueContext<'a>,
    f: &mut CssFormatter<'_, 'a>,
) {
    let value_start = value.span().start;
    let is_block = is_paren_block(value);
    let hugs = is_block || leads_with_paren_block(value);
    let end = flags.last().map_or(value.span().end, |flag| flag.span().end);
    let holds_line_comment = f
        .context()
        .comments()
        .iter_before(end)
        .any(|comment| comment.inline && comment.span.start >= colon_start);
    let follows_line_comment = f
        .context()
        .comments()
        .iter_before(value_start)
        .any(|comment| comment.inline && comment.span.start >= colon_start);
    let sign = spaced_sign(value, f.context().source_text());
    let in_control_directive = f.context().in_control_directive().get();
    let head = format_with(move |f: &mut CssFormatter<'_, 'a>| {
        key.fmt(f);
        value::flush_trailing_value_comments(colon_start, f);
        if follows_line_comment || is_block {
            write!(f, [":", space()]);
        } else {
            write!(f, group(&format_args!(":", soft_line_break_or_space())));
        }
        if let Some(sign) = sign {
            value::flush_value_comments(sign.start, f);
            write!(f, [text(f.context().source_text().text_for(&sign)), space()]);
        }
    });
    let frame = Frame { head: Some(&head), flags };
    let ctx = ValueContext {
        paren_break: ctx.paren_break && is_block,
        tail_bound: None,
        map_break: ctx.map_break && (ctx.decl_prop == Some("$") || !has_arithmetic(value)),
        ..ctx
    };
    let pair = format_with(move |f: &mut CssFormatter<'_, 'a>| match value {
        ComponentValue::SassBinaryExpression(binary) if !in_control_directive => {
            value::write_sass_binary(frame, binary, ctx, f);
        }
        ComponentValue::SassBinaryExpression(_) => {
            let pair = format_with(move |f: &mut CssFormatter<'_, 'a>| {
                head.fmt(f);
                value::write_list_element(value, ctx, f);
            });
            write!(f, group(&indent(&pair)));
        }
        _ => {
            let elements = match value {
                ComponentValue::SassList(list) if list.comma_spans.is_none() => list.elements,
                ComponentValue::SassUnaryExpression(unary) if sign.is_some() => {
                    std::slice::from_ref(&*unary.expr)
                }
                single => std::slice::from_ref(single),
            };
            let key_has_comments =
                f.context().comments().peek().is_some_and(|c| c.span.start < colon_start);
            let lead = if follows_line_comment || hugs || key_has_comments || sign.is_some() {
                &[]
            } else {
                f.context().comments().take_before(value_start)
            };
            let ctx = ValueContext { sole_interpolation: false, ..ctx };
            value::write_led_comma_group(frame, lead, elements, ctx, f);
        }
    });
    let breaks_after_comment = holds_line_comment && !ctx.in_args && !ctx.in_list;
    if hugs || follows_line_comment || breaks_after_comment {
        write!(f, dedent(&pair));
    } else {
        pair.fmt(f);
    }
}

fn spaced_sign<'a>(value: &ComponentValue<'a>, source: SourceText<'a>) -> Option<Span> {
    let ComponentValue::SassUnaryExpression(unary) = value else {
        return None;
    };
    let gap = source.bytes_range(unary.op.span.end, unary.expr.span().start);
    let is_sign =
        matches!(unary.op.kind, SassUnaryOperatorKind::Plus | SassUnaryOperatorKind::Minus);
    (is_sign && !gap.is_empty() && gap.trim_ascii().is_empty()).then(|| to_span(unary.op.span))
}

fn has_arithmetic(value: &ComponentValue<'_>) -> bool {
    match value {
        ComponentValue::SassBinaryExpression(binary) => {
            matches!(
                binary.op.kind,
                SassBinaryOperatorKind::Plus
                    | SassBinaryOperatorKind::Minus
                    | SassBinaryOperatorKind::Multiply
                    | SassBinaryOperatorKind::Division
                    | SassBinaryOperatorKind::Modulo
            ) || has_arithmetic(&binary.left)
                || has_arithmetic(&binary.right)
        }
        ComponentValue::SassList(list) => list.elements.iter().any(has_arithmetic),
        _ => false,
    }
}
