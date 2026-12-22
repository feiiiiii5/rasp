use oxc_formatter_core::{builders::exact_line_breaks, write};
use oxc_markdown_parser::ast::{Block, CodeBlock, CodeBlockKind, Paragraph};

use super::{MarkdownFormatter, column_of, join_pieces, write_lines};

pub const CONTENT_INDENT: usize = 4;

pub fn is_python_block(paragraph: &Paragraph<'_>, f: &MarkdownFormatter<'_, '_>) -> bool {
    let lines = lines(paragraph, f);
    lines
        .array_windows()
        .any(|[(outer, title), (inner, _)]| opens_block(title) && *inner >= outer + CONTENT_INDENT)
}

pub fn write_python_block<'a>(paragraph: &'a Paragraph<'a>, f: &mut MarkdownFormatter<'_, 'a>) {
    let lines: Vec<&'a str> = lines(paragraph, f)
        .into_iter()
        .map(|(indent, line)| f.allocator().alloc_str(&format!("{}{line}", " ".repeat(indent))))
        .collect();
    write_lines(lines, exact_line_breaks(1), f);
}

pub fn inner_code<'a>(
    siblings: &'a [Block<'a>],
    index: usize,
    f: &MarkdownFormatter<'_, '_>,
) -> Option<&'a CodeBlock<'a>> {
    match (&siblings[index - 1], &siblings[index]) {
        (Block::Paragraph(title), Block::CodeBlock(code))
            if matches!(code.kind, CodeBlockKind::Indented) && is_python_block(title, f) =>
        {
            Some(code)
        }
        _ => None,
    }
}

pub fn write_inner_gap(
    siblings: &[Block<'_>],
    index: usize,
    f: &mut MarkdownFormatter<'_, '_>,
) -> bool {
    let Some(code) = inner_code(siblings, index, f) else {
        return false;
    };
    let between =
        f.context().source_text().slice_range(siblings[index - 1].span().end, code.span.start);
    let breaks = between.bytes().filter(|byte| *byte == b'\n').count();
    write!(f, exact_line_breaks(breaks));
    true
}

pub fn write_inner_code<'a>(
    code: &'a CodeBlock<'a>,
    before: usize,
    after: usize,
    f: &mut MarkdownFormatter<'_, 'a>,
) {
    let lines: Vec<&'a str> = join_pieces(&code.lines, f)
        .split('\n')
        .map(|line| {
            let text = line.trim_start_matches(' ');
            let indent = (CONTENT_INDENT + line.len() - text.len() + after).saturating_sub(before);
            if text.is_empty() {
                text
            } else {
                f.allocator().alloc_str(&format!("{}{text}", " ".repeat(indent)))
            }
        })
        .collect();
    write_lines(lines, exact_line_breaks(1), f);
}

fn lines<'a>(paragraph: &Paragraph<'_>, f: &MarkdownFormatter<'_, 'a>) -> Vec<(usize, &'a str)> {
    let source = f.context().source_text().as_str();
    let column = column_of(source, paragraph.span.start);
    let quotes = source[..paragraph.span.start as usize]
        .rsplit('\n')
        .next()
        .unwrap_or_default()
        .matches('>')
        .count();
    f.context()
        .slice(paragraph.span)
        .split('\n')
        .enumerate()
        .map(|(index, line)| {
            if index == 0 {
                return (0, line);
            }
            let (indent, text) = indent_after_quotes(line, quotes);
            (indent.saturating_sub(column), text)
        })
        .collect()
}

pub fn indent_after_quotes(line: &str, quotes: usize) -> (usize, &str) {
    let mut column = 0;
    let mut open = quotes;
    for (at, byte) in line.bytes().enumerate() {
        match byte {
            b' ' => column += 1,
            b'\t' => column += 4 - column % 4,
            b'>' if open > 0 => {
                open -= 1;
                column += 1;
            }
            _ => return (column, &line[at..]),
        }
    }
    (column, "")
}

pub fn opens_block(line: &str) -> bool {
    let Some((marker, rest)) = ["!!!", "???+", "???", "///", "===!", "===+", "==="]
        .iter()
        .find_map(|marker| line.strip_prefix(marker).map(|rest| (*marker, rest)))
    else {
        return false;
    };
    let rest = rest.trim_start_matches(' ');
    if marker.starts_with('=') {
        rest.starts_with('"')
    } else {
        rest.starts_with(|first: char| first.is_ascii_alphabetic() || first == '"')
    }
}
