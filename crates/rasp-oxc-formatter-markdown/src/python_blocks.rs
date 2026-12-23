use oxc_markdown_parser::ast::{Block, Root};

use crate::{
    print::{
        column_of,
        python_block::{CONTENT_INDENT, indent_after_quotes, opens_block},
    },
    tag_lines::visit,
};

pub fn part_python_blocks(root: &Root<'_>, source: &str) -> Option<String> {
    let mut titles = Vec::new();
    visit(&root.children, source, &mut Vec::new(), &mut |block, _| {
        let Block::Paragraph(paragraph) = block else { return };
        let column = column_of(source, paragraph.span.start);
        let quotes = source[..paragraph.span.start as usize]
            .rsplit('\n')
            .next()
            .unwrap_or_default()
            .matches('>')
            .count();
        if column == 0 {
            return;
        }
        let mut start = paragraph.span.start as usize;
        while let Some(end) = source[start..paragraph.span.end as usize].find('\n') {
            start += end + 1;
            if let Some(prefix) = outer_title(source, start, column, quotes) {
                titles.push((start, prefix));
            }
        }
    });
    if titles.is_empty() {
        return None;
    }
    let mut parted = String::with_capacity(source.len() + titles.len() * 2);
    let mut copied = 0;
    for (start, prefix) in titles {
        parted.push_str(&source[copied..start]);
        parted.push_str(prefix);
        parted.push('\n');
        copied = start;
    }
    parted.push_str(&source[copied..]);
    Some(parted)
}

fn outer_title(source: &str, start: usize, column: usize, quotes: usize) -> Option<&str> {
    let mut lines = source[start..].split('\n');
    let line = lines.next()?;
    let own_quotes = leading_quotes(line);
    let (indent, title) = indent_after_quotes(line, own_quotes);
    if !opens_block(title) || (own_quotes >= quotes && indent >= column) {
        return None;
    }
    let nested = indent.saturating_sub(own_quotes * 2);
    if !nested.is_multiple_of(CONTENT_INDENT) {
        return None;
    }
    let (inner, _) = lines
        .take_while(|line| leading_quotes(line) == own_quotes)
        .map(|line| indent_after_quotes(line, own_quotes))
        .find(|(_, text)| !text.is_empty())?;
    let prefix = line[..line.len() - title.len()].trim_end();
    (inner >= indent + CONTENT_INDENT).then_some(prefix)
}

fn leading_quotes(line: &str) -> usize {
    line.bytes()
        .take_while(|byte| matches!(byte, b' ' | b'\t' | b'>'))
        .filter(|byte| *byte == b'>')
        .count()
}
