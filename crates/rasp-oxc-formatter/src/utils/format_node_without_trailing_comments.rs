use oxc_ast::Comment;
use oxc_span::GetSpan;

use crate::{
    Format,
    formatter::{JsFormatContext, JsFormatter, JsFormatterExt as _},
    utils::typecast::cast_target_end,
};

/// Generic wrapper for formatting a node without its trailing comments.
///
/// This wrapper temporarily hides comments that appear after the node's span end position,
/// effectively preventing trailing comments from being formatted while preserving all other
/// comment formatting behavior (leading comments, internal comments).
pub struct FormatNodeWithoutTrailingComments<'b, T>(pub &'b T);

impl<'a, T> Format<'a, JsFormatContext<'a>> for FormatNodeWithoutTrailingComments<'_, T>
where
    T: Format<'a, JsFormatContext<'a>> + GetSpan,
{
    fn fmt(&self, f: &mut JsFormatter<'_, 'a>) {
        // A JSDoc cast target's hidden range starts past its cast parens (see `cast_target_end`);
        // a suppression comment there keeps the plain span for the suppressed path below.
        let node_end = cast_target_end(self.0.span(), f)
            .filter(|end| !f.comments().has_trailing_suppression_comment(*end))
            .unwrap_or(self.0.span().end);

        if f.comments().has_trailing_suppression_comment(node_end) {
            f.context_mut().comments_mut().mark_suppressed(self.0.span().start);
            let previous_limit = f.context_mut().comments_mut().limit_comments_up_to(node_end);
            self.0.fmt(f);
            f.context_mut().comments_mut().restore_view_limit(previous_limit);
            return;
        }

        format_content_without_comments_after(self.0, node_end, f);
    }
}

pub struct FormatBeforeSameLineToken<'b, T> {
    pub node: &'b T,
    pub next_start: u32,
    pub keeps_comments_in_parentheses: bool,
}

impl<T: GetSpan> FormatBeforeSameLineToken<'_, T> {
    pub fn hidden_comments_start(&self, f: &JsFormatter<'_, '_>) -> Option<u32> {
        let node_end = self.node.span().end;
        let comments = f.comments().comments_in_range(node_end, self.next_start);
        if !comments.iter().any(Comment::is_multiline_block)
            || comments.iter().any(|comment| f.comments().is_suppression_comment(comment))
        {
            return None;
        }
        let (_, behind_token) = f.comments().split_at_token_before(self.next_start);
        let before_len = comments.len().saturating_sub(behind_token.len());
        let (before_token, behind_token) = comments.split_at(before_len);
        let first = before_token.iter().find(|comment| {
            !self.keeps_comments_in_parentheses
                && (comment.is_multiline_block() || comment.preceded_by_newline())
        });
        if first.is_none() && !behind_token.iter().any(Comment::is_multiline_block) {
            return None;
        }
        first.or(behind_token.first()).map(|comment| comment.span.start)
    }
}

impl<'a, T> Format<'a, JsFormatContext<'a>> for FormatBeforeSameLineToken<'_, T>
where
    T: Format<'a, JsFormatContext<'a>> + GetSpan,
{
    fn fmt(&self, f: &mut JsFormatter<'_, 'a>) {
        let Some(hidden_start) = self.hidden_comments_start(f) else {
            self.node.fmt(f);
            return;
        };
        let previous_limit = f.context_mut().comments_mut().limit_comments_up_to(hidden_start);
        self.node.fmt(f);
        f.context_mut().comments_mut().restore_view_limit(previous_limit);
    }
}

/// Formats `content` while hiding comments that start at or after `end`,
/// for content that has no usable span (e.g. `format_with` closures) or
/// when the limit position differs from the content's span end.
///
/// Prefer [`FormatNodeWithoutTrailingComments`] when the content implements [`GetSpan`];
/// it also handles trailing suppression comments.
pub fn format_content_without_comments_after<'a, T>(
    content: &T,
    end: u32,
    f: &mut JsFormatter<'_, 'a>,
) where
    T: Format<'a, JsFormatContext<'a>>,
{
    // Hiding a trailing suppression comment would silently reformat the suppressed content;
    // every caller must check (or route through `FormatNodeWithoutTrailingComments`, which does) before hiding.
    debug_assert!(!f.comments().has_trailing_suppression_comment(end));

    // Save the current comment view limit and temporarily restrict it
    // to hide comments that start at or after the end position.
    let previous_limit = f.context_mut().comments_mut().limit_comments_up_to(end);

    // Format the content with the restricted comment view.
    // This allows all comments within the content's span to be formatted normally,
    // but hides any trailing comments that come after it.
    content.fmt(f);

    // Restore the previous comment view limit
    f.context_mut().comments_mut().restore_view_limit(previous_limit);
}
