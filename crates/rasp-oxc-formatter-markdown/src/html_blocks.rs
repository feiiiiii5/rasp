use std::ops::Range;

use oxc_markdown_parser::{Span, ast::Block};

use crate::format::ParsedMarkdown;

impl ParsedMarkdown<'_> {
    pub fn html_block_lines(&self) -> Vec<Range<usize>> {
        let mut spans = Vec::new();
        collect(&self.root.children, &mut spans);
        if spans.is_empty() {
            return Vec::new();
        }
        let newlines: Vec<usize> = memchr::memchr_iter(b'\n', self.source.as_bytes()).collect();
        let line_of = |offset: usize| newlines.partition_point(|newline| *newline < offset);
        spans
            .into_iter()
            .map(|span| {
                let start = span.start as usize;
                let text = span.slice(self.source).trim_end_matches('\n');
                line_of(start)..line_of(start + text.len()) + 1
            })
            .collect()
    }
}

fn collect(blocks: &[Block<'_>], spans: &mut Vec<Span>) {
    for block in blocks {
        match block {
            Block::HtmlBlock(html) => spans.push(html.span),
            Block::Blockquote(quote) => collect(&quote.children, spans),
            Block::List(list) => {
                for item in &list.children {
                    collect(&item.children, spans);
                }
            }
            Block::FootnoteDefinition(footnote) => collect(&footnote.children, spans),
            Block::ContainerDirective(directive) => collect(&directive.children, spans),
            _ => {}
        }
    }
}
