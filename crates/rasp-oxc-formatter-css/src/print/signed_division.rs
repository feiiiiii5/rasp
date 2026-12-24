use oxc_css_parser::ast::{ComponentValue, SassUnaryExpression, SassUnaryOperatorKind};

use crate::{context::CssFormatContext, format::to_span};

/// `1 / - 2` and `- 1 / 2` divide in Sass, `1 / -2` and `-1 / 2` are two numbers with a slash;
/// `- -$a` is a number, `--$a` a name.
pub(super) fn sign_needs_its_space(
    unary: &SassUnaryExpression<'_>,
    context: &CssFormatContext<'_>,
) -> bool {
    let operand = unary.expr.span();
    if matches!(unary.op.kind, SassUnaryOperatorKind::Minus)
        && context.source_text().text_for(&to_span(operand)).starts_with('-')
    {
        return true;
    }
    is_number(&unary.expr)
        && (follows_a_number_and_a_slash(unary.op.span.start, context)
            || precedes_a_slash_and_a_number(operand.end, context))
}

fn is_number(value: &ComponentValue<'_>) -> bool {
    matches!(
        value,
        ComponentValue::Number(_) | ComponentValue::Dimension(_) | ComponentValue::Percentage(_)
    )
}

fn starts_a_number(text: &str) -> bool {
    text.trim_start_matches(['-', '+']).starts_with(|c: char| c.is_ascii_digit() || c == '.')
}

fn precedes_a_slash_and_a_number(position: u32, context: &CssFormatContext<'_>) -> bool {
    let after = text_after(position, context);
    let Some(divisor) = after.strip_prefix('/') else {
        return false;
    };
    let divisor = text_after(end_of_text(context) - length(divisor), context);
    let signed = divisor.trim_start_matches(['-', '+']);
    starts_a_number(text_after(end_of_text(context) - length(signed), context))
}

fn follows_a_number_and_a_slash(position: u32, context: &CssFormatContext<'_>) -> bool {
    let Some(dividend) = text_before(position, context).strip_suffix('/') else {
        return false;
    };
    let dividend = text_before(length(dividend), context);
    let is_part = |c: char| c.is_alphanumeric() || matches!(c, '.' | '%' | '_' | '-' | '$' | '+');
    starts_a_number(&dividend[dividend.trim_end_matches(is_part).len()..])
}

fn text_after<'a>(mut position: u32, context: &CssFormatContext<'a>) -> &'a str {
    let source = context.source_text();
    let end = end_of_text(context);
    loop {
        let text = source.slice_range(position, end).trim_ascii_start();
        position = end - length(text);
        match context.comments().last_starting_before(position + 1) {
            Some(comment) if comment.span.end > position => position = comment.span.end,
            _ => return text,
        }
    }
}

fn text_before<'a>(mut position: u32, context: &CssFormatContext<'a>) -> &'a str {
    let source = context.source_text();
    loop {
        let text = source.slice_range(0, position).trim_ascii_end();
        position = length(text);
        match context.comments().last_starting_before(position) {
            Some(comment) if comment.span.end >= position => position = comment.span.start,
            _ => return text,
        }
    }
}

fn end_of_text(context: &CssFormatContext<'_>) -> u32 {
    length(&context.source_text())
}

fn length(text: &str) -> u32 {
    u32::try_from(text.len()).unwrap_or(u32::MAX)
}
