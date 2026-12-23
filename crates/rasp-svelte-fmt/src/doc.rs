use std::num::NonZeroU32;

use oxc_formatter_core::{
    DedentMode, FormatElement, Group, IndentWidth, LineMode, Tag, text_width,
};

use crate::tree::is_blank;

#[derive(Debug)]
pub(crate) enum Doc<'a> {
    Text(&'a str),
    Line,
    Softline,
    Hardline,
    Literalline,
    BreakParent,
    List(Vec<Self>),
    Group(Box<Self>),
    Indent(Box<Self>),
    Dedent(Box<Self>),
    Fill(Vec<Self>),
    LineSuffix(Box<Self>),
    Code(Vec<FormatElement<'a>>),
}

pub(crate) fn group(contents: Doc<'_>) -> Doc<'_> {
    Doc::Group(Box::new(contents))
}

pub(crate) fn indent(contents: Doc<'_>) -> Doc<'_> {
    Doc::Indent(Box::new(contents))
}

pub(crate) fn dedent(contents: Doc<'_>) -> Doc<'_> {
    Doc::Dedent(Box::new(contents))
}

pub(crate) const EMPTY: Doc<'static> = Doc::Text("");

impl<'a> Doc<'a> {
    pub(crate) fn is_line(&self) -> bool {
        match self {
            Self::Line | Self::Softline | Self::Hardline | Self::Literalline => true,
            Self::List(parts) => parts.iter().all(Self::is_line),
            _ => false,
        }
    }

    fn is_empty(&self) -> bool {
        match self {
            Self::Text(text) => text.is_empty(),
            Self::Line | Self::Softline => true,
            Self::List(parts) => parts.is_empty(),
            Self::Fill(parts) => parts.iter().all(Self::is_empty),
            Self::Group(contents)
            | Self::Indent(contents)
            | Self::Dedent(contents)
            | Self::LineSuffix(contents) => contents.is_empty(),
            Self::Code(elements) => elements.is_empty(),
            Self::Hardline | Self::Literalline | Self::BreakParent => false,
        }
    }

    fn is_trimmed(&self) -> bool {
        self.is_line()
            || matches!(self, Self::BreakParent)
            || matches!(self, Self::Text(text) if is_blank(text))
    }

    fn parts_mut(&mut self) -> Option<&mut Vec<Self>> {
        match self {
            Self::List(parts) | Self::Fill(parts) => Some(parts),
            Self::Group(contents) => contents.parts_mut(),
            _ => None,
        }
    }

    pub(crate) fn lower(self, width: IndentWidth, limit: usize, out: &mut Vec<FormatElement<'a>>) {
        match self {
            Self::Text(text) => {
                if !text.is_empty() {
                    out.push(FormatElement::text(text, width));
                    if text.contains('\n') && text_width(text, width) as usize > limit {
                        out.push(FormatElement::ExpandParent);
                    }
                }
            }
            Self::Line => out.push(FormatElement::Line(LineMode::SoftOrSpace)),
            Self::Softline => out.push(FormatElement::Line(LineMode::Soft)),
            Self::Hardline => out.push(FormatElement::Line(LineMode::ExactLineBreaks(
                NonZeroU32::MIN,
            ))),
            Self::Literalline => out.push(FormatElement::Line(LineMode::Literal)),
            Self::BreakParent => out.push(FormatElement::ExpandParent),
            Self::List(parts) => {
                for part in parts {
                    part.lower(width, limit, out);
                }
            }
            Self::Group(contents) => {
                out.push(FormatElement::Tag(Tag::StartGroup(Group::new())));
                contents.lower(width, limit, out);
                out.push(FormatElement::Tag(Tag::EndGroup));
            }
            Self::Indent(contents) => {
                out.push(FormatElement::Tag(Tag::StartIndent));
                contents.lower(width, limit, out);
                out.push(FormatElement::Tag(Tag::EndIndent));
            }
            Self::Dedent(contents) => {
                out.push(FormatElement::Tag(Tag::StartDedent(DedentMode::Level)));
                contents.lower(width, limit, out);
                out.push(FormatElement::Tag(Tag::EndDedent(DedentMode::Level)));
            }
            Self::LineSuffix(contents) => {
                out.push(FormatElement::Tag(Tag::StartLineSuffix));
                contents.lower(width, limit, out);
                out.push(FormatElement::Tag(Tag::EndLineSuffix));
            }
            Self::Fill(parts) => lower_fill(parts, width, limit, out),
            Self::Code(elements) => out.extend(elements),
        }
    }
}

fn lower_fill<'a>(
    parts: Vec<Doc<'a>>,
    width: IndentWidth,
    limit: usize,
    out: &mut Vec<FormatElement<'a>>,
) {
    let separators_are_words =
        matches!(parts.as_slice(), [first, Doc::Text(_), ..] if first.is_line());
    let entry = |part: Doc<'a>, out: &mut Vec<FormatElement<'a>>| {
        out.push(FormatElement::Tag(Tag::StartEntry));
        part.lower(width, limit, out);
        out.push(FormatElement::Tag(Tag::EndEntry));
    };
    if separators_are_words {
        for (index, part) in parts.into_iter().enumerate() {
            if index % 2 == 0 {
                out.push(FormatElement::Tag(Tag::StartFill));
                entry(part, out);
                out.push(FormatElement::Tag(Tag::EndFill));
            } else {
                part.lower(width, limit, out);
            }
        }
    } else {
        out.push(FormatElement::Tag(Tag::StartFill));
        for part in parts {
            entry(part, out);
        }
        out.push(FormatElement::Tag(Tag::EndFill));
    }
}

pub(crate) fn trim(parts: &mut Vec<Doc<'_>>) {
    trim_start(parts);
    trim_end(parts);
}

fn trim_start(parts: &mut Vec<Doc<'_>>) {
    let kept = parts
        .iter()
        .position(|doc| !doc.is_empty() && !doc.is_trimmed())
        .unwrap_or(parts.len());
    if kept > 0 {
        if parts.drain(..kept).all(|doc| doc.is_empty()) {
            trim_start(parts);
        }
    } else if let Some(parts) = parts.first_mut().and_then(Doc::parts_mut) {
        trim_start(parts);
    }
}

fn trim_end(parts: &mut Vec<Doc<'_>>) {
    let kept = parts
        .iter()
        .rposition(|doc| !doc.is_empty() && !doc.is_trimmed())
        .map_or(0, |last| last + 1);
    if kept < parts.len() {
        if parts.drain(kept..).all(|doc| doc.is_empty()) {
            trim_end(parts);
        }
    } else if let Some(parts) = parts.last_mut().and_then(Doc::parts_mut) {
        trim_end(parts);
    }
}
