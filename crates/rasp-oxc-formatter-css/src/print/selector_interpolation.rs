use oxc_css_parser::ast::{
    InterpolableIdent, SassInterpolatedIdent, SassInterpolatedIdentElement, SimpleSelector,
};
use oxc_formatter_core::{
    SourceText,
    builders::{soft_line_break_or_space, space, text},
    write,
};

use crate::{
    format::to_span,
    print::{
        CssFormatter,
        value::{self, ValueContext},
    },
};

enum Piece<'a> {
    Raw(&'a str),
    Gap,
    Plus,
}

fn quoted_end(bytes: &[u8], start: usize) -> Option<usize> {
    let quote = bytes[start];
    let mut i = start + 1;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 2,
            b'#' if bytes.get(i + 1) == Some(&b'{') => return None,
            byte if byte == quote => return Some(i + 1),
            _ => i += 1,
        }
    }
    None
}

fn pieces(raw: &str) -> Option<Vec<Piece<'_>>> {
    let bytes = raw.as_bytes();
    let mut pieces = Vec::new();
    let mut depth = 0usize;
    let mut start = 0;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'"' | b'\'' => {
                i = quoted_end(bytes, i)?;
                continue;
            }
            b'(' => depth += 1,
            b')' => depth = depth.checked_sub(1)?,
            b'/' if matches!(bytes.get(i + 1), Some(b'/' | b'*')) => return None,
            b'\\' | b'{' | b'}' | b'[' | b']' => return None,
            b',' | b'>' | b'~' | b':' if depth == 0 => return None,
            byte if depth == 0 && (byte == b'+' || byte.is_ascii_whitespace()) => {
                let end = i + bytes[i..]
                    .iter()
                    .take_while(|b| **b == b'+' || b.is_ascii_whitespace())
                    .count();
                if start < i {
                    pieces.push(Piece::Raw(&raw[start..i]));
                }
                match raw[i..end].trim_ascii() {
                    "" => pieces.push(Piece::Gap),
                    "+" if start < i && end < bytes.len() => pieces.push(Piece::Plus),
                    _ => return None,
                }
                start = end;
                i = end;
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    if start < bytes.len() {
        pieces.push(Piece::Raw(&raw[start..]));
    }
    (depth == 0).then_some(pieces)
}

fn inner<'a>(
    element: &SassInterpolatedIdentElement<'a>,
    source: SourceText<'a>,
) -> Option<&'a str> {
    let SassInterpolatedIdentElement::Expression(interpolation) = element else {
        return None;
    };
    source.text_for(&to_span(interpolation.span)).strip_prefix("#{")?.strip_suffix('}')
}

fn element_pieces<'a>(
    interp: &SassInterpolatedIdent<'a>,
    source: SourceText<'a>,
) -> Option<Vec<Option<Vec<Piece<'a>>>>> {
    interp
        .elements
        .iter()
        .map(|element| match element {
            SassInterpolatedIdentElement::Static(_) => Some(None),
            SassInterpolatedIdentElement::Expression(_) => {
                inner(element, source).and_then(pieces).map(Some)
            }
            SassInterpolatedIdentElement::Placeholder(_) => None,
        })
        .collect()
}

pub(super) fn write_selector_interpolation<'a>(
    interp: &SassInterpolatedIdent<'a>,
    f: &mut CssFormatter<'_, 'a>,
) {
    let source = f.context().source_text();
    let Some(written) = element_pieces(interp, source) else {
        let was = f.context().in_control_directive().replace(false);
        let ctx = ValueContext { no_break: true, ..ValueContext::default() };
        value::write_sass_interpolated_ident(interp, ctx, f);
        f.context().in_control_directive().set(was);
        return;
    };
    for (element, pieces) in interp.elements.iter().zip(written) {
        let Some(pieces) = pieces else {
            if let SassInterpolatedIdentElement::Static(part) = element {
                write!(f, text(source.text_for(&to_span(part.span))));
            }
            continue;
        };
        write!(f, "#{");
        for piece in pieces {
            match piece {
                Piece::Raw(raw) => value::write_adjusted_verbatim(raw, f),
                Piece::Gap => write!(f, soft_line_break_or_space()),
                Piece::Plus => write!(f, [soft_line_break_or_space(), "+", space()]),
            }
        }
        write!(f, "}");
    }
}

pub(super) fn gaps_inside(selector: &SimpleSelector<'_>, source: SourceText<'_>) -> usize {
    let ident = match selector {
        SimpleSelector::Class(class) => &class.name,
        SimpleSelector::Id(id) => &id.name,
        SimpleSelector::Nesting(nesting) => match &nesting.suffix {
            Some(suffix) => suffix,
            None => return 0,
        },
        SimpleSelector::Type(oxc_css_parser::ast::TypeSelector::TagName(tag)) => &tag.name.name,
        _ => return 0,
    };
    let InterpolableIdent::SassInterpolated(interp) = ident else {
        return 0;
    };
    element_pieces(interp, source).map_or(0, |elements| {
        elements.iter().flatten().flatten().filter(|piece| !matches!(piece, Piece::Raw(_))).count()
            * 2
    })
}
