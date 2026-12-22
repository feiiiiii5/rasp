use oxc_span::{GetSpan, Span};

use crate::{
    Format,
    ast_nodes::{AstNode, AstNodes},
    formatter::{
        JsFormatter,
        prelude::*,
        trivia::{FormatTrailingComments, format_leading_comments, format_trailing_comments},
    },
    print::FormatWrite,
    utils::{
        suppressed::FormatSuppressedNode,
        typecast::{TypeCast, classify_type_cast},
    },
    write,
};

pub fn write_called_function<'parent, 'a, T>(
    node: &AstNode<'parent, 'a, T>,
    f: &mut JsFormatter<'_, 'a>,
) -> bool
where
    T: GetSpan,
    AstNode<'parent, 'a, T>: FormatWrite<'a>,
{
    let span = node.span();
    let has_arguments = match node.parent() {
        AstNodes::CallExpression(call) if call.is_callee_span(span) => !call.arguments.is_empty(),
        AstNodes::TaggedTemplateExpression(tagged) if tagged.tag.span() == span => false,
        _ => return false,
    };
    if !matches!(classify_type_cast(span, f), TypeCast::None) {
        return false;
    }
    let trailing_end = trailing_comments_end(span, node.parent().span().end, has_arguments, f);
    if trailing_end.is_none() && f.comments().comments_before(span.start).is_empty() {
        return false;
    }
    let suppressed = f.comments().is_span_suppressed(span);
    let content = format_with(|f: &mut JsFormatter<'_, 'a>| {
        write!(f, format_leading_comments(Span::new(node.leading_comments_start(), span.end)));
        if suppressed {
            FormatSuppressedNode(span).fmt(f);
        } else {
            node.write(f);
        }
        if let Some(end) = trailing_end {
            let comments = f.context_mut().comments_mut();
            comments.restore_view_limit(None);
            comments.limit_comments_up_to(end);
            let comments = f.context().comments().comments_before(end);
            FormatTrailingComments::Comments(comments).fmt(f);
        }
    });
    write!(f, ["(", soft_block_indent(&content), ")"]);
    if trailing_end.is_none() {
        format_trailing_comments(node.parent().span(), span, node.following_span_start).fmt(f);
    }
    true
}

fn trailing_comments_end(
    span: Span,
    parent_end: u32,
    has_arguments: bool,
    f: &JsFormatter<'_, '_>,
) -> Option<u32> {
    let mut end = span.end;
    for comment in f.comments().all_comments_in_range(span.end, parent_end) {
        let after_function = f.source_text().all_bytes_match(end, comment.span.start, |byte| {
            byte.is_ascii_whitespace() || matches!(byte, b')' | b'?' | b'.')
        });
        if !after_function {
            break;
        }
        if has_arguments && comment.preceded_by_newline() {
            return None;
        }
        end = comment.span.end;
    }
    (end > span.end).then_some(end)
}
