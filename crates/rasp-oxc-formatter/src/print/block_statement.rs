use oxc_allocator::ArenaVec;
use oxc_ast::ast::*;

use super::FormatWrite;
use crate::{
    ast_nodes::{AstNode, AstNodes},
    format_args,
    formatter::{prelude::*, trivia::FormatLeadingComments},
    utils::{is_dropped_statement, suppressed::FormatSuppressedNode},
    write,
};

impl<'a> Format<'a, JsFormatContext<'a>> for AstNode<'_, 'a, ArenaVec<'a, Statement<'a>>> {
    fn fmt(&self, f: &mut JsFormatter<'_, 'a>) {
        f.join_nodes_with_hardline()
            .entries(self.iter().filter(|stmt| !is_dropped_statement(stmt.as_ref())));
    }
}

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, BlockStatement<'a>> {
    fn write(&self, f: &mut JsFormatter<'_, 'a>) {
        if is_template_tag(self, f) {
            write!(f, FormatSuppressedNode(self.span));
            if f.source_text().next_byte_skipping(self.span.end, |_| false) == Some(b';') {
                write!(f, ";");
            }
            return;
        }
        write!(f, "{");

        if is_empty_block(&self.body) {
            if f.context().comments().has_comment_before(self.span.end) {
                write!(f, block_indent(&format_dangling_comments(self.span)));
            } else if is_non_collapsible(self.parent()) {
                write!(f, hard_line_break());
            }
        } else {
            write!(f, block_indent(&self.body()));
        }
        write!(f, "}");
    }
}

fn is_template_tag(block: &BlockStatement<'_>, f: &JsFormatter<'_, '_>) -> bool {
    let [Statement::BlockStatement(inner)] = &block.body[..] else {
        return false;
    };
    let source = f.source_text().text_for(&block.span);
    matches!(&inner.body[..], [Statement::ExpressionStatement(_)])
        && !source.contains(['\n', '\r'])
        && source
            .strip_prefix("{{")
            .and_then(|tag| tag.strip_suffix("}}"))
            .is_some_and(|tag| !tag.trim_end().ends_with(';'))
}

pub fn write_block_with_first_comments<'a>(
    block: &AstNode<'_, 'a, BlockStatement<'a>>,
    f: &mut JsFormatter<'_, 'a>,
) -> bool {
    let first_comments = f.context().comments().comments_before(block.span.start);
    if first_comments.is_empty() {
        return false;
    }
    let comments = FormatLeadingComments::Comments(first_comments);
    if is_empty_block(&block.body) {
        let dangling = format_dangling_comments(block.span);
        write!(f, ["{", block_indent(&format_args!(comments, dangling)), "}"]);
    } else {
        write!(f, ["{", block_indent(&format_args!(comments, block.body())), "}"]);
    }
    true
}

pub fn is_empty_block(block: &[Statement<'_>]) -> bool {
    block.iter().all(is_dropped_statement)
}

/// Formatting of curly braces for an:
/// * empty block: same line `{}`,
/// * empty block that is the 'bons' or 'alt' of an if statement: two lines `{\n}`
/// * non empty block: put each stmt on its own line: `{\nstmt1;\nstmt2;\n}`
/// * non empty block with comments (trailing comments on {, or leading comments on })
fn is_non_collapsible(parent: &AstNodes<'_, '_>) -> bool {
    match parent {
        AstNodes::FunctionBody(_)
        | AstNodes::ForStatement(_)
        | AstNodes::WhileStatement(_)
        | AstNodes::DoWhileStatement(_)
        | AstNodes::TSExternalModuleDeclaration(_)
        | AstNodes::TSNamespaceDeclaration(_)
        | AstNodes::TSGlobalDeclaration(_) => false,
        AstNodes::CatchClause(catch) => {
            // prettier collapse the catch block when it don't have `finalizer`, insert a new line when it has `finalizer`
            matches!(catch.parent(), AstNodes::TryStatement(try_stmt) if try_stmt.finalizer().is_some())
        }
        _ => true,
    }
}
