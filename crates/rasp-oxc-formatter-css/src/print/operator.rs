use oxc_css_parser::ast::ComponentValue;
use oxc_formatter_core::SourceText;

use super::value::is_number_ish;
use crate::format::to_span;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Operand {
    Word,
    Number,
    Call,
    Quoted,
    Parens,
    Interpolation,
    Negated,
}

impl Operand {
    fn left(value: &ComponentValue<'_>, source: SourceText<'_>) -> Self {
        if let ComponentValue::SassBinaryExpression(binary) = value {
            return Self::left(&binary.right, source);
        }
        let text = source.text_for(&to_span(value.span()));
        match text.as_bytes().last() {
            Some(b'}') => Self::Interpolation,
            Some(b'"' | b'\'') => Self::Quoted,
            Some(b')') if text.starts_with('(') => Self::Parens,
            Some(b')') => Self::Call,
            _ if is_number_ish(value) => Self::Number,
            _ => Self::Word,
        }
    }

    fn right(value: &ComponentValue<'_>, source: SourceText<'_>) -> Self {
        let text = source.text_for(&to_span(value.span()));
        match text.as_bytes().first() {
            Some(b'#') if text.starts_with("#{") => Self::Interpolation,
            Some(b'"' | b'\'') => Self::Quoted,
            Some(b'(') => Self::Parens,
            Some(b'-') if text.starts_with("-(") || text.starts_with("-#{") => Self::Negated,
            _ if is_number_ish(value) => Self::Number,
            _ if text.ends_with(')') => Self::Call,
            _ => Self::Word,
        }
    }

    const fn is_literal(self) -> bool {
        matches!(self, Self::Number | Self::Quoted | Self::Parens)
    }
}

pub(super) fn operator_gaps<'a>(
    left: &ComponentValue<'a>,
    operator: &str,
    right: &ComponentValue<'a>,
    before: bool,
    after: bool,
    source: SourceText<'a>,
) -> (bool, bool) {
    use Operand::{Call, Interpolation, Negated, Number, Parens, Quoted, Word};
    let negates_variable = source.text_for(&to_span(right.span())).starts_with("-@");
    let left = Operand::left(left, source);
    let right = Operand::right(right, source);
    match operator {
        "-" => (before, after || (!before && left == Word && right == Quoted)),
        "and" | "or" => (true, true),
        "*" => (before || left != Interpolation, after || right != Interpolation),
        "+" | "/" => match (left, right) {
            (_, Negated) => (before, after),
            _ if negates_variable && !before && !after => (false, false),
            (Word, Interpolation) if operator == "/" => (before, after),
            (Interpolation, _) => (before, after || right != Interpolation),
            (_, Interpolation) => (true, after || operator == "+"),
            _ if left.is_literal() && right.is_literal() => (before, after || right == Parens),
            (Word, _) if operator == "/" => (before, before || after || right == Quoted),
            _ => (true, true),
        },
        _ => (
            before || matches!(left, Call | Quoted | Parens),
            after
                || right == Quoted
                || (!before
                    && left == Number
                    && right == Parens
                    && !matches!(operator, "!=" | ">" | ">=")),
        ),
    }
}
