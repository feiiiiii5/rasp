use oxc_markdown_parser::ast::{Block, Root};

pub fn join_tag_lines(root: &Root<'_>, source: &str) -> Option<String> {
    let mut tags = Vec::new();
    visit(&root.children, &mut |block| {
        if let Block::HtmlBlock(html) = block
            && html.kind == 7
        {
            tags.push(html.span.start as usize);
        }
    });
    if tags.is_empty() {
        return None;
    }
    let mut lines = Vec::new();
    visit(&root.children, &mut |block| {
        let Block::Paragraph(paragraph) = block else { return };
        let Some(line_end) = source[paragraph.span.end as usize..].find('\n') else { return };
        let next = paragraph.span.end as usize + line_end + 1;
        let next_end = source[next..].find('\n').map_or(source.len(), |at| next + at);
        if let Some(&tag) = tags.iter().find(|&&tag| (next..next_end).contains(&tag)) {
            let start = paragraph.span.start as usize;
            let line_start = source[..start].rfind('\n').map_or(0, |at| at + 1);
            let before_text = &source[line_start..start];
            let before_tag = &source[next..tag];
            let opens_nothing = before_tag.chars().all(|c| matches!(c, ' ' | '\t' | '>'))
                && before_tag.matches('>').count() <= before_text.matches('>').count();
            if opens_nothing {
                lines.push((next, tag, before_text));
            }
        }
    });
    let mut joined = String::with_capacity(source.len());
    let mut copied = 0;
    for (next, tag, before_text) in lines {
        joined.push_str(&source[copied..next]);
        joined.extend(before_text.chars().map(|c| if matches!(c, '>' | '\t') { c } else { ' ' }));
        copied = tag;
    }
    joined.push_str(&source[copied..]);
    (copied > 0 && joined != source).then_some(joined)
}

fn visit<'b, 'a>(blocks: &'b [Block<'a>], on_block: &mut impl FnMut(&'b Block<'a>)) {
    for block in blocks {
        on_block(block);
        match block {
            Block::Blockquote(quote) => visit(&quote.children, on_block),
            Block::List(list) => {
                for item in &list.children {
                    visit(&item.children, on_block);
                }
            }
            Block::ContainerDirective(directive) => visit(&directive.children, on_block),
            Block::FootnoteDefinition(definition) => visit(&definition.children, on_block),
            _ => {}
        }
    }
}
