//! Blockquotes: `> ` before the first line, then before every line the body breaks into
//! (`prefix_align`; a blank line inside prints as `>`).

use oxc_formatter_core::{
    builders::{mark_as_root, prefix_align},
    write,
};
use oxc_markdown_parser::ast::Blockquote;

use crate::context::Container;

use super::{MarkdownFormatter, block, format_with};

pub fn write_blockquote<'a>(quote: &'a Blockquote<'a>, f: &mut MarkdownFormatter<'_, 'a>) {
    // An empty one is `>`: the printer never trims a trailing space
    if quote.children.is_empty() {
        write!(f, ">");
        return;
    }
    let body = format_with(|f| {
        block::write_blocks(&quote.children, block::Parent::Container { top_level: false }, f);
    });
    f.context().enter_container(Container::Quote);
    // The prefixed column is the root that verbatim continuation lines return to
    write!(f, ["> ", prefix_align(&"> ", &mark_as_root(&body))]);
    f.context().leave_container();
}
