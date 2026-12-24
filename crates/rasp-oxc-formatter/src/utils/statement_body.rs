use oxc_ast::{
    Comment,
    ast::{CallExpression, NewExpression, Statement},
};
use oxc_formatter_core::Format;
use oxc_span::GetSpan;

use crate::{
    ast_nodes::{AstNode, AstNodeKind, AstNodes},
    formatter::{
        JsFormatContext, JsFormatter, JsFormatterExt as _,
        prelude::{
            empty_line, expand_parent, format_once, hard_line_break, line_suffix_boundary,
            soft_line_indent_or_space, space,
        },
        trivia::{FormatCommentBeforeContent, FormatLeadingComments, FormatTrailingComments},
    },
    print::semicolon::write_suppressed_statement,
    utils::{
        call_expression::{comments_kept_before_argument, comments_kept_by_callee},
        format_node_without_trailing_comments::FormatNodeWithoutTrailingComments,
    },
    write,
};

/// The separator between a construct's head and its `{`-delimited body,
/// followed by the pending head-side comments, which stay OUTSIDE the braces (head-body comment policy):
/// a same-line comment follows the space,
/// a line comment then forces the `{` onto the next line via its own break,
/// and an own-line comment keeps its own line:
///
/// ```js
/// while (x) /* c */ {}
///
/// while (x) // c
/// {}
///
/// if (x)
/// // c
/// {
/// }
/// ```
///
/// The caller prints the body (or its `{`) right after;
/// when the head ends with a node, print it via `FormatNodeWithoutTrailingComments`,
/// so its generic trailing pass cannot claim a line comment first.
/// A pending `space()` a caller has already emitted is safe:
/// the printer coalesces consecutive spaces and drops them at a line start.
pub fn write_head_body_separator(body_start: u32, f: &mut JsFormatter<'_, '_>) {
    let comments = f.context().comments().comments_before(body_start);
    if comments
        .first()
        .is_some_and(|comment| comment.preceded_by_newline() || comment.is_multiline_block())
    {
        write!(f, hard_line_break());
    } else {
        write!(f, space());
    }
    FormatLeadingComments::Comments(comments).fmt(f);
}

pub fn write_head_body_separator_moving_into_body(
    body_start: u32,
    moves_into_body: impl Fn(&Comment) -> bool,
    f: &mut JsFormatter<'_, '_>,
) {
    let comments = f.context().comments().comments_before(body_start);
    let outer_len = comments.iter().position(moves_into_body).unwrap_or(comments.len());
    let outer = &comments[..outer_len];
    if outer.first().is_some_and(Comment::preceded_by_newline) {
        write!(f, hard_line_break());
    } else {
        write!(f, space());
    }
    FormatLeadingComments::Comments(outer).fmt(f);
}

pub fn write_body_first_comments(body_start: u32, f: &mut JsFormatter<'_, '_>) {
    let comments = f.context().comments().comments_before(body_start);
    FormatLeadingComments::Comments(comments).fmt(f);
}

pub fn has_body_first_comments(body_start: u32, f: &JsFormatter<'_, '_>) -> bool {
    !f.context().comments().comments_before(body_start).is_empty()
}

pub fn is_own_line_or_end_of_line_comment(comment: &Comment) -> bool {
    comment.preceded_by_newline() || comment.followed_by_newline()
}

/// Prints `node` with its generic trailing pass suppressed, then its trailing
/// comments bounded at the next `character` (a `:` clause colon, a head's `)`).
/// The caller prints that token next; comments past it are left pending
/// (they lead whatever follows). Without the bound, the generic pass would
/// claim an end-of-line comment and flush it past the following body's `{`.
///
/// Returns whether a claimed line comment is riding a `line_suffix`:
/// the caller must guarantee a line break RIGHT AFTER its token (write one, or already have one),
/// or the flush drags the comment past whatever else follows.
/// [`write_node_with_terminator`] wraps the token-plus-flush half.
#[must_use = "a riding line comment needs a line break right after the caller's token"]
pub fn write_node_with_trailing_comments_before<'a, T>(
    node: &T,
    character: u8,
    f: &mut JsFormatter<'_, 'a>,
) -> bool
where
    T: Format<'a, JsFormatContext<'a>> + GetSpan,
{
    FormatNodeWithoutTrailingComments(node).fmt(f);
    write_trailing_comments_before(node.span().end, character, f)
}

/// [`write_node_with_trailing_comments_before`] plus the terminator itself
/// and the flush break a riding line comment requires.
/// For an in-head terminator whose following content brings no break of its own
/// (a label's or a single-block case test's `:`).
pub fn write_node_with_terminator<'a, T>(
    node: &T,
    terminator: &'static str,
    f: &mut JsFormatter<'_, 'a>,
) where
    T: Format<'a, JsFormatContext<'a>> + GetSpan,
{
    let needs_flush = write_node_with_trailing_comments_before(node, terminator.as_bytes()[0], f);
    write!(f, terminator);
    if needs_flush {
        write!(f, hard_line_break());
    }
}

/// Formats a node, then [`write_comments_before_opener`] for the `opener` after it
/// (a call's `?.`, `<` or `(`, a module's `with` or `assert`).
pub struct FormatBeforeOpener<'b, T>(pub &'b T, pub u8);

impl<'a, T> Format<'a, JsFormatContext<'a>> for FormatBeforeOpener<'_, T>
where
    T: Format<'a, JsFormatContext<'a>> + GetSpan,
{
    fn fmt(&self, f: &mut JsFormatter<'_, 'a>) {
        FormatNodeWithoutTrailingComments(self.0).fmt(f);
        write_comments_before_opener(self.0.span().end, self.1, f);
    }
}

pub struct FormatNewCallee<'b, 'a>(pub &'b AstNode<'b, 'a, NewExpression<'a>>);

impl<'a> Format<'a, JsFormatContext<'a>> for FormatNewCallee<'_, 'a> {
    fn fmt(&self, f: &mut JsFormatter<'_, 'a>) {
        let callee = self.0.callee();
        let Some(argument) = self.0.arguments.first() else {
            write!(f, [callee]);
            return;
        };
        FormatNodeWithoutTrailingComments(&callee).fmt(f);
        let before_opener =
            f.context().comments().comments_before_character(callee.span().end, b'(');
        if before_opener.iter().any(|comment| f.comments().is_type_cast_comment(comment)) {
            return;
        }
        let comments =
            comments_kept_before_argument(before_opener, argument.span().start, false, f);
        write_comments_between_blocks(comments, f);
    }
}

pub struct FormatCallee<'b, 'a>(pub &'b AstNode<'b, 'a, CallExpression<'a>>);

impl<'a> Format<'a, JsFormatContext<'a>> for FormatCallee<'_, 'a> {
    fn fmt(&self, f: &mut JsFormatter<'_, 'a>) {
        FormatNodeWithoutTrailingComments(&self.0.callee()).fmt(f);
        write_comments_kept_by_callee(self.0, f);
    }
}

pub fn write_comments_kept_by_callee(call: &CallExpression<'_>, f: &mut JsFormatter<'_, '_>) {
    let comments = comments_kept_by_callee(call, f);
    let ends_line = comments.last().is_some_and(Comment::is_line)
        && !comments.iter().any(Comment::preceded_by_newline);
    if ends_line {
        write!(f, [FormatTrailingComments::Comments(comments), line_suffix_boundary()]);
    } else {
        write_comments_between_blocks(comments, f);
    }
}

/// Prints the pending comments before `opener` (a call's `?.`, `<` or `(`, a module's `with` or `assert`)
/// on the preceding node's side,
/// the same as before a `}`-to-keyword gap's keyword ([`write_comments_between_blocks`]).
pub fn write_comments_before_opener(start: u32, opener: u8, f: &mut JsFormatter<'_, '_>) {
    let comments = f.context().comments().comments_before_character(start, opener);
    write_comments_between_blocks(comments, f);
}

/// The node-less half of [`write_node_with_trailing_comments_before`]:
/// prints the pending comments bounded at the next `character` as trailing comments
/// (e.g. an empty for-head slot's comments before its `;`),
/// with the same returned flush obligation.
#[must_use = "a riding line comment needs a line break right after the caller's token"]
pub fn write_trailing_comments_before(
    start: u32,
    character: u8,
    f: &mut JsFormatter<'_, '_>,
) -> bool {
    let comments = f.context().comments().comments_before_character(start, character);
    write_trailing_comments(comments, f)
}

/// [`write_trailing_comments_before`] for an already bounded run of pending `comments`
/// (e.g. an array hole's before its `,`).
///
/// Right after an opener (`(`, `[`) nothing precedes to trail, so every comment prints in place:
/// same-line block comments glue to it (`for (/* c */;;)`, `[/* c */, a]`),
/// and a same-line run ending in a line comment moves to its own line as a whole (the opener rule).
#[must_use = "a riding line comment needs a line break right after the caller's token"]
pub fn write_trailing_comments<'a>(comments: &'a [Comment], f: &mut JsFormatter<'_, 'a>) -> bool {
    let Some(first) = comments.first() else { return false };
    let same_line_count =
        comments.iter().take_while(|comment| !comment.preceded_by_newline()).count();
    let after_opener =
        matches!(f.source_text().previous_non_whitespace_byte(first.span.start), Some(b'(' | b'['));
    let (same_line, in_place) = if after_opener {
        if comments[..same_line_count].last().is_some_and(Comment::is_line) {
            write!(f, hard_line_break());
        }
        (&[][..], comments)
    } else {
        comments.split_at(same_line_count)
    };

    FormatTrailingComments::Comments(same_line).fmt(f);
    // Own-line comments print in place, never via `line_suffix`:
    // deferred, they would escape past the caller's token (and whatever follows before the flush).
    // The hard break both flushes a pending same-line line comment and expands the enclosing group,
    // as FORMATTER_POLICY's best-effort "comment position kept" applied here requires;
    // the caller's token follows a block comment directly (`/* c */;`),
    // the stable form its own broken output re-parses to.
    for (index, comment) in in_place.iter().enumerate() {
        if !comment.preceded_by_newline() {
            // Glued to the opener, or continuing the previous comment's line (`/* a */ // b`)
            if index > 0 {
                write!(f, space());
            }
        } else if f.lines_before(comment.span) > 1 {
            write!(f, empty_line());
        } else {
            write!(f, hard_line_break());
        }
        write!(f, FormatCommentBeforeContent::new(comment));
    }
    // The in-place loop's breaks have already flushed a pending same-line line comment
    in_place.is_empty() && same_line.last().is_some_and(Comment::is_line)
}

/// Comments between a block's `}` and a following keyword (`else`/`catch`/`finally`)
/// keep their positions: the same-line prefix trails the previous block,
/// own-line comments keep their own lines (ending with their own break or space).
///
/// A same-line line comment rides a `line_suffix` and flushes at the emitted
/// hard break — NEVER at a `line_suffix_boundary`, whose presence would
/// poison the preceding group's fits measurement and expand content that fits.
///
/// Returns whether the caller still has to write its default separator
/// before the keyword (`false` when the comments ended with their own).
pub fn write_comments_between_blocks<'a>(
    comments: &'a [Comment],
    f: &mut JsFormatter<'_, 'a>,
) -> bool {
    let same_line_count =
        comments.iter().take_while(|comment| !comment.preceded_by_newline()).count();
    let (same_line, own_line) = comments.split_at(same_line_count);

    if !same_line.is_empty() {
        FormatTrailingComments::Comments(same_line).fmt(f);
    }
    if let Some(first) = own_line.first() {
        // Flushes a pending same-line line comment, then starts the own-line run
        write!(f, hard_line_break());
        if f.lines_before(first.span) > 1 {
            write!(f, empty_line());
        }
        FormatLeadingComments::Comments(own_line).fmt(f);
        false
    } else if same_line.last().is_some_and(Comment::is_line) {
        // Only the last same-line comment can be a line comment
        // (anything after one starts a new line, landing in `own_line`)
        write!(f, hard_line_break());
        false
    } else {
        true
    }
}

pub struct FormatStatementBody<'a, 'b> {
    body: &'b AstNode<'b, 'a, Statement<'a>>,
    force_space: bool,
}

impl<'a, 'b> FormatStatementBody<'a, 'b> {
    pub fn new(body: &'b AstNode<'b, 'a, Statement<'a>>) -> Self {
        Self { body, force_space: false }
    }

    /// Prevents that the consequent is formatted on its own line and indented by one level and
    /// instead gets separated by a space.
    pub fn with_forced_space(mut self, forced: bool) -> Self {
        self.force_space = forced;
        self
    }
}

impl<'a> Format<'a, JsFormatContext<'a>> for FormatStatementBody<'a, '_> {
    fn fmt(&self, f: &mut JsFormatter<'_, 'a>) {
        let kind = self.body.as_kind();
        if let AstNodeKind::EmptyStatement(empty) = &kind {
            // The `;` IS the body (content), so the head-body separator applies before it too;
            // without comments no separator is written (`while (x);`).
            let comments = f.context().comments().comments_before(empty.span.start);
            if !comments.is_empty() {
                write!(f, space());
                FormatLeadingComments::Comments(comments).fmt(f);
            }
            f.context_mut().comments_mut().mark_semicolon_in_place(empty.span.start);
            write!(f, empty);
        } else if let AstNodeKind::BlockStatement(block) = &kind {
            write_head_body_separator(block.span().start, f);
            write!(f, [block]);
        } else if self.force_space {
            write!(f, [space(), self.body]);
        } else {
            let body_span = self.body.span();
            let consequent_has_trailing_line_comment = matches!(
                self.body.parent(),
                AstNodes::IfStatement(if_stmt)
                    if if_stmt.consequent.span() == body_span
                        && if_stmt.alternate.as_ref().is_some_and(|alternate| {
                            let source = f.source_text();
                            let has_comment_before_semicolon =
                                f.comments().all_comments_before(body_span.end).last().is_some_and(
                                    |comment| {
                                        comment.span.start > body_span.start
                                            && comment.preceded_by_newline()
                                            && source
                                                .slice_range(comment.span.end, body_span.end)
                                                .trim()
                                                == ";"
                                    },
                                );
                            if has_comment_before_semicolon {
                                return false;
                            }
                            let mut gap_start = body_span.end;
                            f.comments()
                                .all_comments_in_range(body_span.end, alternate.span().start)
                                .take_while(|comment| {
                                    let before_else =
                                        !source.bytes_contain(gap_start, comment.span.start, b'e');
                                    gap_start = comment.span.end;
                                    before_else && !comment.preceded_by_newline()
                                })
                                .any(Comment::is_line)
                        })
            );
            let has_own_line_comment = f
                .comments()
                .comments_before(body_span.start)
                .first()
                .is_some_and(Comment::preceded_by_newline);
            if consequent_has_trailing_line_comment || has_own_line_comment {
                write!(f, expand_parent());
            }
            write!(
                f,
                [soft_line_indent_or_space(&format_once(|f| {
                    // Only live for a suppressed `if` consequent (`stuff() // oxfmt-ignore` before `else`):
                    // print it verbatim, then flush its end-of-line comments.
                    // Otherwise the `IfStatement` wrapper has hidden everything past the consequent already,
                    // and this reduces to the `else` arm.
                    let body_span = self.body.span();
                    let is_consequent_of_if_statement_parent = matches!(
                        self.body.parent(),
                        AstNodes::IfStatement(if_stmt)
                        if if_stmt.consequent.span() == body_span && if_stmt.alternate.is_some()
                    );
                    if is_consequent_of_if_statement_parent {
                        // A suppressed consequent still hands its terminator to the formatter
                        if write_suppressed_statement(self.body, f) {
                            let comments = f.context().comments().comments_before(body_span.end);
                            let behind =
                                f.context().comments().end_of_line_comments_after(body_span.end);
                            let has_suppression = |comments: &[Comment]| {
                                comments.iter().any(|c| f.comments().is_suppression_comment(c))
                            };
                            if has_suppression(comments)
                                || (has_suppression(behind)
                                    && !comments.iter().any(Comment::preceded_by_newline))
                            {
                                FormatTrailingComments::Comments(comments).fmt(f);
                            }
                        } else {
                            write!(f, FormatNodeWithoutTrailingComments(self.body));
                        }
                        if f.comments().comments_before(body_span.end).is_empty() {
                            let comments =
                                f.context().comments().end_of_line_comments_after(body_span.end);
                            FormatTrailingComments::Comments(comments).fmt(f);
                        }
                    } else {
                        write!(f, self.body);
                    }
                }))]
            );
        }
    }
}
