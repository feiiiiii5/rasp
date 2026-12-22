use std::ops::Range;

use oxc_markdown_parser::{
    Segment, Span,
    ast::{Block, CodeBlockKind},
};

use crate::{format::ParsedMarkdown, snippets::has_snippet_line};

impl ParsedMarkdown<'_> {
    pub fn verbatim_lines(&self, is_fragment: impl Fn(&str) -> bool) -> Vec<Range<usize>> {
        let mut spans = Vec::new();
        let keeps = |lines: &[Segment]| {
            let code = Segment::join(self.source, lines);
            has_snippet_line(&code) || is_fragment(&code)
        };
        collect(&self.root.children, &keeps, &mut spans);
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

fn collect(blocks: &[Block<'_>], keeps: &impl Fn(&[Segment]) -> bool, spans: &mut Vec<Span>) {
    for block in blocks {
        match block {
            Block::HtmlBlock(html) => spans.push(html.span),
            Block::CodeBlock(code)
                if matches!(code.kind, CodeBlockKind::Fenced { .. }) && keeps(&code.lines) =>
            {
                spans.push(code.span);
            }
            Block::Blockquote(quote) => collect(&quote.children, keeps, spans),
            Block::List(list) => {
                for item in &list.children {
                    collect(&item.children, keeps, spans);
                }
            }
            Block::FootnoteDefinition(footnote) => collect(&footnote.children, keeps, spans),
            Block::ContainerDirective(directive) => collect(&directive.children, keeps, spans),
            _ => {}
        }
    }
}
