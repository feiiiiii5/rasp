use oxc_ast::Comment;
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
    let parent_end = node.parent().span().end;
    let (has_following, comments_end) = match node.parent() {
        AstNodes::CallExpression(call) if call.is_callee_span(span) => {
            let start = call.arguments.first().map(|argument| argument.span().start);
            let end = start.map_or(parent_end, |start| {
                start_with_leading_comments(start, f, |comment| {
                    !comment.preceded_by_newline() && !comment.followed_by_newline()
                })
            });
            (start.is_some(), end)
        }
        AstNodes::TaggedTemplateExpression(tagged) if tagged.tag.span() == span => {
            let start = tagged.quasi.span.start;
            (true, start_with_leading_comments(start, f, |_| true))
        }
        _ => return false,
    };
    if !matches!(classify_type_cast(span, f), TypeCast::None) {
        return false;
    }
    let trailing_end = trailing_comments_end(span, comments_end, has_following, f);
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
    comments_end: u32,
    has_following: bool,
    f: &JsFormatter<'_, '_>,
) -> Option<u32> {
    let mut end = span.end;
    for comment in f.comments().all_comments_in_range(span.end, comments_end) {
        let after_function = f.source_text().all_bytes_match(end, comment.span.start, |byte| {
            byte.is_ascii_whitespace() || matches!(byte, b')' | b'?' | b'.')
        });
        if !after_function {
            break;
        }
        if has_following && comment.preceded_by_newline() {
            break;
        }
        end = comment.span.end;
    }
    (end > span.end).then_some(end)
}

fn start_with_leading_comments(
    mut start: u32,
    f: &JsFormatter<'_, '_>,
    may_lead: impl Fn(&Comment) -> bool,
) -> u32 {
    for comment in f.comments().all_comments_before(start).iter().rev() {
        let is_next_to_start = f.source_text().all_bytes_match(comment.span.end, start, |byte| {
            byte.is_ascii_whitespace() || byte == b'('
        });
        if !is_next_to_start || !may_lead(comment) {
            break;
        }
        start = comment.span.start;
    }
    start
}
