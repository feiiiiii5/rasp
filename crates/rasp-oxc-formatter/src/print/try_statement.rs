use oxc_ast::ast::*;
use oxc_span::GetSpan;

use crate::{
    ast_nodes::AstNode,
    format_args,
    formatter::{
        JsFormatter,
        prelude::*,
        trivia::{FormatLeadingComments, FormatTrailingComments},
    },
    write,
};

use super::{FormatWrite, block_statement::write_block_with_first_comments};
use crate::utils::{
    format_node_without_trailing_comments::FormatNodeWithoutTrailingComments,
    statement_body::{
        is_own_line_or_end_of_line_comment, write_comments_between_blocks,
        write_head_body_separator, write_head_body_separator_moving_into_body,
    },
};

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, TryStatement<'a>> {
    fn write(&self, f: &mut JsFormatter<'_, 'a>) {
        let block = self.block();
        let handler = self.handler();
        let finalizer = self.finalizer();

        write!(f, "try");
        write_head_body_separator_moving_into_body(
            block.span.start,
            is_own_line_or_end_of_line_comment,
            f,
        );
        if !write_block_with_first_comments(&block, f) {
            write_block_before_keyword(&block, handler.is_some() || finalizer.is_some(), f);
        }

        if let Some(handler) = handler {
            write!(f, space());
            write_block_before_keyword(&handler, finalizer.is_some(), f);
        }
        if let Some(finalizer) = finalizer {
            // Lexical scan for the keyword's first byte: the gap holds only trivia and `finally`.
            let previous_end = handler.map_or(block.span().end, |handler| handler.span().end);
            let before_keyword =
                f.context().comments().comments_before_character(previous_end, b'f');
            let head_has_comments =
                f.context().comments().comments_before(finalizer.span.start).len()
                    > before_keyword.len();
            let kept_len = if head_has_comments {
                before_keyword.len()
            } else {
                before_keyword
                    .iter()
                    .position(is_own_line_or_end_of_line_comment)
                    .unwrap_or(before_keyword.len())
            };
            // The pending space is dropped at a line start and coalesced otherwise
            write_comments_between_blocks(&before_keyword[..kept_len], f);
            write!(f, [space(), "finally"]);
            if kept_len < before_keyword.len() {
                write!(f, space());
                write_block_with_first_comments(&finalizer, f);
            } else {
                write_head_body_separator(finalizer.span.start, f);
                write!(f, finalizer);
            }
        }
    }
}

/// Prints `node`, suppressing its generic trailing pass when a keyword (`catch`/`finally`) follows,
/// so it cannot claim a line comment past that keyword; the keyword site splits the comments instead.
fn write_block_before_keyword<'a, T>(node: &T, keyword_follows: bool, f: &mut JsFormatter<'_, 'a>)
where
    T: Format<'a, JsFormatContext<'a>> + GetSpan,
{
    if keyword_follows {
        FormatNodeWithoutTrailingComments(node).fmt(f);
    } else {
        node.fmt(f);
    }
}

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, CatchClause<'a>> {
    fn write(&self, f: &mut JsFormatter<'_, 'a>) {
        let leading_comments = f.context().comments().comments_before(self.span.start);
        let block = self.body();
        let head_has_comments =
            f.context().comments().comments_before(block.span.start).len() > leading_comments.len();
        let kept_len = if head_has_comments {
            leading_comments.len()
        } else {
            leading_comments
                .iter()
                .position(is_own_line_or_end_of_line_comment)
                .unwrap_or(leading_comments.len())
        };
        if write_comments_between_blocks(&leading_comments[..kept_len], f) {
            write!(f, space());
        }

        let param = format_with(|f| {
            let param = self.param();
            if param.as_ref().is_some_and(|param| f.comments().is_span_suppressed(param.span())) {
                write!(f, group(&format_args!("(", soft_block_indent(&param), ")")));
            } else {
                write!(f, param);
            }
        });
        if kept_len < leading_comments.len() {
            let snapshot = f.context().comments().snapshot();
            f.context_mut().comments_mut().skip_comments_before(self.span.start);
            write!(f, ["catch", space(), param]);
            f.context_mut().comments_mut().restore(snapshot);
            write!(f, space());
            write_block_with_first_comments(&block, f);
        } else {
            write!(f, ["catch", space(), param]);
            write_head_body_separator(block.span.start, f);
            write!(f, block);
        }
    }
}

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, CatchParameter<'a>> {
    fn write(&self, f: &mut JsFormatter<'_, 'a>) {
        write!(f, "(");

        let span = self.pattern.span();

        let leading_comments = f.context().comments().comments_before(span.start);
        let leading_comment_with_break = leading_comments
            .iter()
            .any(|comment| comment.is_line() || comment.followed_by_newline());

        let trailing_comments =
            f.context().comments().comments_before_character(self.span().end, b')');
        let trailing_comment_with_break = trailing_comments
            .iter()
            .any(|comment| comment.is_line() || comment.preceded_by_newline());

        if leading_comment_with_break || trailing_comment_with_break {
            write!(
                f,
                soft_block_indent(&format_with(|f| {
                    write!(f, [FormatLeadingComments::Comments(leading_comments)]);
                    write!(f, self.pattern());
                    write!(f, self.type_annotation());
                    // Re-queried after the cursor advanced:
                    // the pattern may have printed part of the earlier `trailing_comments` slice already
                    let remaining =
                        f.context().comments().comments_before_character(self.span().end, b')');
                    write!(f, FormatTrailingComments::Comments(remaining));
                }))
            );
        } else {
            write!(f, self.pattern());
            write!(f, self.type_annotation());
        }

        // Bound the trailing print at the `)`:
        // the generic pass would claim an end-of-line comment past it and flush it beyond the catch body's `{`.
        // (Re-queried again: the branch above advances the cursor.)
        let remaining = f.context().comments().comments_before_character(self.span().end, b')');
        write!(f, FormatTrailingComments::Comments(remaining));

        write!(f, ")");
    }
}
