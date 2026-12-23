//! Block dispatch and the blank-line policy between siblings.

use oxc_formatter_core::{
    FormatElements, MemoizeFormat,
    builders::{
        exact_line_breaks, group, hard_line_break, literal_line_break, mark_as_root,
        soft_line_break_or_space, space, space_align, text, token,
    },
    format_args,
    spec::{is_suppression_marker, parse_page_front_matter},
    write,
};
use oxc_markdown_parser::{
    Span,
    ast::{
        Block, CodeBlockKind, FootnoteDefinition, Heading, HeadingKind, HtmlBlock, Liquid,
        ListMarker, MathBlock,
    },
    lexical,
};

use crate::{
    context::{Container, DirectiveAround, MarkdownFormatContext},
    options::ProseWrap,
};

use super::{
    MarkdownFormatter, blockquote, code, column_of, format_with, inline, join_pieces, line_shape,
    link, list, python_block, table, with_depth, write_indented_lines, write_lines, write_verbatim,
};

/// What contains the blocks being written; the gap policy depends on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Parent {
    Root,
    /// `loose`: spread, or a blank line before the next item.
    /// `after_checkbox`: the block follows a task checkbox on its line.
    ListItem {
        loose: bool,
        after_checkbox: bool,
    },
    /// Blockquote, footnote definition or container directive.
    /// `top_level`: no prefix / indent above (a directive at the root, or in such a directive).
    Container {
        top_level: bool,
    },
}

impl Parent {
    /// No prefix / indent above: the root, or a `top_level` container.
    const fn is_top_level(self) -> bool {
        matches!(self, Self::Root | Self::Container { top_level: true })
    }
}

fn tagged_list_end(
    siblings: &[Block<'_>],
    index: usize,
    ctx: &MarkdownFormatContext<'_>,
) -> Option<usize> {
    let source = ctx.source_text().as_str();
    let indent = |block: &Block<'_>| {
        let start = block.span().start;
        let text = &source[start as usize..];
        column_of(source, start) + text.len() - text.trim_start_matches(' ').len()
    };
    let list = indent(siblings.get(index).filter(|block| matches!(block, Block::List(_)))?);
    let inside = |block: &Block<'_>| indent(block) > list + 1;
    let pairs = siblings[index..]
        .windows(2)
        .take_while(|pair| {
            matches!(pair[1], Block::List(_) | Block::Liquid(_))
                || inside(&pair[1])
                || !ctx.has_blank_between(pair[0].span().end, pair[1].span().start)
        })
        .count();
    siblings[index..=index + pairs]
        .windows(2)
        .any(|pair| matches!(pair[0], Block::Liquid(_)) && inside(&pair[1]))
        .then_some(index + pairs)
}

fn ends_in_liquid(block: &Block<'_>) -> bool {
    match block {
        Block::Blockquote(quote) => quote.children.last(),
        Block::List(list) => list.children.last().and_then(|item| item.children.last()),
        _ => return matches!(block, Block::Liquid(_)),
    }
    .is_some_and(ends_in_liquid)
}

/// Emits sibling blocks with a blank line between them, except where one line break is the rule
/// (tight list items, adjacent HTML, consecutive definitions, ...).
///
/// `<!-- prettier-ignore -->` (or `oxfmt-ignore`) freezes the next block;
/// `-start` / `-end` pairs freeze the range between them.
pub fn write_blocks<'a>(
    blocks: &'a [Block<'a>],
    parent: Parent,
    f: &mut MarkdownFormatter<'_, 'a>,
) {
    let mut index = 0;
    let mut below_liquid = false;
    let mut passed = 0;
    while index < blocks.len() {
        let block = &blocks[index];
        if index > 0 {
            write_gap(blocks, index, parent, f);
        }
        if parent == Parent::Root {
            for previous in passed..index {
                below_liquid = next_is_below_liquid(blocks, previous, below_liquid, f);
            }
            passed = index;
        }

        if parent == Parent::Root
            && let Some(end) = tagged_list_end(blocks, index, f.context())
        {
            write_verbatim(Span::new(block.span().start, blocks[end].span().end), f);
            index = end + 1;
            continue;
        }

        // `<!-- prettier-ignore-start -->` ... `<!-- prettier-ignore-end -->`: the range is source text.
        // Only at the document root and in directives with no prefix / indent above them
        // (top-level for Prettier, which has no directives); nested elsewhere, the comments are plain HTML.
        if parent.is_top_level()
            && let Some(end) = ignore_range_end(blocks, index, f)
        {
            let source = f.context().source_text();
            let start_comment = block.span();
            let end_comment = blocks[end].span();
            write_verbatim(start_comment, f);
            write!(f, text(source.slice_range(start_comment.end, end_comment.start)));
            write_verbatim(end_comment, f);
            index = end + 1;
            continue;
        }

        if let Some(end) = write_definition_list(blocks, index, f) {
            index = end + 1;
            continue;
        }
        if ends_in_open_math(block, f.context().source_text().as_str()) {
            let end = index + 1..blocks.len();
            let end = end
                .take_while(|&next| {
                    let previous = blocks[next - 1].span().end;
                    !f.context().has_blank_between(previous, blocks[next].span().start)
                })
                .last();
            if let Some(end) = end {
                write_verbatim(Span::new(block.span().start, blocks[end].span().end), f);
                index = end + 1;
                continue;
            }
        }

        if parent == Parent::Root
            && below_liquid
            && let Some(indent) =
                line_indent(block, f).filter(|indent| (2..=3).contains(&indent.len()))
        {
            write!(f, text(indent));
            write!(
                f,
                space_align(
                    indent.len(),
                    &format_with(|f| write_block(block, blocks, index, parent, f))
                )
            );
        } else {
            write_block(block, blocks, index, parent, f);
        }
        index += 1;
    }
}

fn line_indent<'a>(block: &Block<'_>, f: &MarkdownFormatter<'_, 'a>) -> Option<&'a str> {
    let before = f.context().source_text().slice_range(0, block.span().start);
    let line = &before[before.rfind('\n').map_or(0, |at| at + 1)..];
    line.bytes().all(|b| b == b' ').then_some(line)
}

/// Whether the blocks after `siblings[index]` stand below a template tag, when `below` says so for the block itself.
fn next_is_below_liquid(
    siblings: &[Block<'_>],
    index: usize,
    below: bool,
    f: &MarkdownFormatter<'_, '_>,
) -> bool {
    match &siblings[index] {
        Block::Heading(_) => false,
        block @ Block::Liquid(_) if !below => {
            line_indent(block, f) == Some("")
                && siblings.get(index + 1).is_some_and(|next| {
                    f.context().has_blank_between(block.span().end, next.span().start)
                })
        }
        _ => below,
    }
}

pub fn write_definition_list(
    siblings: &[Block<'_>],
    index: usize,
    f: &mut MarkdownFormatter<'_, '_>,
) -> Option<usize> {
    let end = definition_end(siblings, index, f)?;
    let column = column_of(f.context().source_text().as_str(), siblings[index].span().start);
    write_kept_blocks(&siblings[index..=end], column, f);
    Some(end)
}

pub fn write_kept_blocks(blocks: &[Block<'_>], column: usize, f: &mut MarkdownFormatter<'_, '_>) {
    let [first, ..] = blocks else { return };
    let span = Span::new(first.span().start, blocks[blocks.len() - 1].span().end);
    let lines = f.context().slice(span).trim_end_matches('\n').split('\n').enumerate();
    write_lines(
        lines.map(|(index, line)| {
            let prefix = line.bytes().take(column).take_while(|byte| matches!(byte, b' ' | b'>'));
            if index == 0 { line } else { &line[prefix.count()..] }
        }),
        exact_line_breaks(1),
        f,
    );
}

pub fn definition_end(
    siblings: &[Block<'_>],
    index: usize,
    f: &MarkdownFormatter<'_, '_>,
) -> Option<usize> {
    let source = f.context().source_text().as_str();
    let Block::Paragraph(paragraph) = &siblings[index] else { return None };
    let mut start = paragraph.span.start as usize;
    let marker = paragraph
        .span
        .slice(source)
        .split_inclusive('\n')
        .filter_map(|line| {
            let text = line.trim_start_matches([' ', '\t', '>']);
            let at = start + line.len() - text.len();
            start += line.len();
            text.strip_prefix(':')?.starts_with([' ', '\t']).then_some(at)
        })
        .last()?;
    let column = source[..marker].len() - source[..marker].rfind('\n').map_or(0, |line| line + 1);
    let inside = siblings[index + 1..]
        .iter()
        .take_while(|block| {
            let text = &source[block.span().start as usize..];
            let indent = text.len() - text.trim_start_matches(' ').len();
            column_of(source, block.span().start) + indent > column
        })
        .count();
    (inside > 0).then_some(index + inside)
}

fn ends_in_open_math(block: &Block<'_>, source: &str) -> bool {
    match block {
        Block::Blockquote(quote) => quote.children.last(),
        Block::List(list) => list.children.last().and_then(|item| item.children.last()),
        Block::MathBlock(math) => return is_open_math(math, source),
        _ => None,
    }
    .is_some_and(|last| ends_in_open_math(last, source))
}

fn is_open_math(math: &MathBlock<'_>, source: &str) -> bool {
    let text = math.span.slice(source).trim_end();
    let fence = text.len() - text.trim_start_matches('$').len();
    let last = text.rsplit_once('\n').map_or("", |(_, line)| line);
    let end = last.trim_start_matches([' ', '\t', '>']);
    end.len() < fence || end.bytes().any(|byte| byte != b'$')
}

fn write_gap(
    siblings: &[Block<'_>],
    index: usize,
    parent: Parent,
    f: &mut MarkdownFormatter<'_, '_>,
) {
    if python_block::write_inner_gap(siblings, index, f) {
        return;
    }
    if write_hard_break_beside_tag(siblings, index, f) {
        return;
    }
    super::write_gap(double_gap(siblings, index, parent, f), f);
}

pub fn write_hard_break_beside_tag(
    siblings: &[Block<'_>],
    index: usize,
    f: &mut MarkdownFormatter<'_, '_>,
) -> bool {
    let (previous, node) = (&siblings[index - 1], &siblings[index]);
    let gap = f.context().source_text().slice_range(previous.span().end, node.span().start);
    let kept = matches!(
        (previous, node),
        (Block::Liquid(_), Block::Liquid(_) | Block::Paragraph(_))
            | (Block::Paragraph(_), Block::Liquid(_) | Block::ContainerDirective(_))
    ) && !f.context().has_blank_between(previous.span().end, node.span().start)
        && gap
            .split('\n')
            .next()
            .is_some_and(|end| end.len() > 1 && end.bytes().all(|b| b == b' '));
    if kept {
        write!(f, [token("  "), mark_as_root(&literal_line_break())]);
    }
    kept
}

/// Whether `siblings[index]` gets a blank line before it.
pub fn double_gap(
    siblings: &[Block<'_>],
    index: usize,
    parent: Parent,
    f: &MarkdownFormatter<'_, '_>,
) -> bool {
    let (previous, node) = (&siblings[index - 1], &siblings[index]);
    let ctx = f.context();
    let adjacent = !ctx.has_blank_between(previous.span().end, node.span().start);

    // ```
    // [a]: b
    // [c]: d
    // Text
    // ===
    // ```
    // mdast starts the heading at the first definition (they were the heading paragraph's first lines),
    // and Prettier keeps them together only when that start lies on an earlier line than the last definition's end:
    // the run has two definitions, or its one definition spans lines.
    if adjacent
        && matches!(previous, Block::Definition(_))
        && matches!(node, Block::Heading(h) if matches!(h.kind, HeadingKind::Setext { .. }))
    {
        let after_definition = index >= 2
            && matches!(siblings[index - 2], Block::Definition(_))
            && !ctx.has_blank_between(siblings[index - 2].span().end, previous.span().start);
        let multi_line =
            ctx.source_text().bytes_contain(previous.span().start, previous.span().end, b'\n');
        return !after_definition && !multi_line;
    }

    // A nested list keeps its blank line after a block whose last line it would otherwise continue
    if matches!(node, Block::List(_))
        && matches!(parent, Parent::ListItem { .. })
        && matches!(
            previous,
            Block::CodeBlock(_)
                | Block::Paragraph(_)
                | Block::HtmlBlock(_)
                | Block::Liquid(_)
                | Block::MathBlock(_)
                | Block::Definition(_)
                | Block::ContainerDirective(_)
        )
        && !adjacent
    {
        return true;
    }

    let is_sibling_node = matches!((previous, node), (Block::Definition(_), Block::Definition(_)));
    let in_tight_list_item = match parent {
        Parent::ListItem { loose, .. } => matches!(node, Block::List(_)) || !loose,
        _ => false,
    };
    let prev_is_ignore = ignore_kind(previous, f) == Some(IgnoreKind::Next);
    let html_after_html = matches!((previous, node), (Block::HtmlBlock(_), Block::HtmlBlock(_)));
    // A type 7 HTML block can only follow a paragraph without a blank line as a lazy line of a container
    // (a micromark quirk, oxc-markdown-parser DIVERGENCES.md);
    // printed with the container's prefix it needs the blank line to stay a block.
    // Prettier prints it adjacent, where it becomes paragraph text (DIVERGENCES.md#lazy-html-block).
    let html_after_paragraph =
        matches!((previous, node), (Block::Paragraph(_), Block::HtmlBlock(h)) if h.kind != 7);
    let list_in_python_paragraph = f.options().python_markdown
        && matches!((previous, node), (Block::Paragraph(_), Block::List(_)));
    let liquid = ends_in_liquid(previous) || matches!(node, Block::Liquid(_));
    let directive_in_text = matches!(
        (previous, node),
        (Block::ContainerDirective(_) | Block::Paragraph(_), Block::ContainerDirective(_))
            | (Block::ContainerDirective(_), Block::Paragraph(_) | Block::HtmlBlock(_))
    );
    // The rest of a paragraph a definition was split from,
    // whose first line would open a block at a block start (`<Badge />`):
    // kept on the definition's next line, a continuation as in the source
    let remainder_after_definition = || {
        matches!((previous, node),
            (Block::Definition(_), Block::Paragraph(p)) if line_shape::first_line_opens_block(&p.children, f))
    };

    !(is_sibling_node
        || in_tight_list_item
        || prev_is_ignore
        || (adjacent
            && (html_after_html
                || html_after_paragraph
                || list_in_python_paragraph
                || liquid
                || directive_in_text
                || remainder_after_definition())))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum IgnoreKind {
    Next,
    Start,
    End,
}

/// `<!-- prettier-ignore -->` / `<!-- oxfmt-ignore -->` and their `-start` / `-end` forms as a whole HTML block.
/// Asked several times per block, so it bails on the first byte before joining anything.
fn ignore_kind(block: &Block<'_>, f: &MarkdownFormatter<'_, '_>) -> Option<IgnoreKind> {
    let Block::HtmlBlock(html) = block else { return None };

    let source = f.context().source_text().as_str();
    let (first, last) = (html.lines.first()?, html.lines.last()?);
    if !first.span.slice(source).starts_with("<!--") || !last.span.slice(source).ends_with("-->") {
        return None;
    }
    let value = join_pieces(&html.lines, f);
    let inner = value.strip_circumfix("<!--", "-->")?.trim();
    if is_suppression_marker(inner) {
        return Some(IgnoreKind::Next);
    }
    if let Some(marker) = inner.strip_suffix("-start")
        && is_suppression_marker(marker)
    {
        return Some(IgnoreKind::Start);
    }
    if let Some(marker) = inner.strip_suffix("-end")
        && is_suppression_marker(marker)
    {
        return Some(IgnoreKind::End);
    }
    None
}

/// The index of the `-end` comment closing an ignore range opened at `index`, if any.
fn ignore_range_end(
    blocks: &[Block<'_>],
    index: usize,
    f: &MarkdownFormatter<'_, '_>,
) -> Option<usize> {
    if ignore_kind(&blocks[index], f) != Some(IgnoreKind::Start) {
        return None;
    }
    (index + 1..blocks.len()).find(|&i| ignore_kind(&blocks[i], f) == Some(IgnoreKind::End))
}

/// `<!-- prettier-ignore -->` right before `siblings[index]`: the block is printed as source text.
pub fn is_ignored(siblings: &[Block<'_>], index: usize, f: &MarkdownFormatter<'_, '_>) -> bool {
    index > 0 && ignore_kind(&siblings[index - 1], f) == Some(IgnoreKind::Next)
}

/// `siblings[index]` is `block`; some blocks look at their neighbors.
pub fn write_block<'a>(
    block: &'a Block<'a>,
    siblings: &'a [Block<'a>],
    index: usize,
    parent: Parent,
    f: &mut MarkdownFormatter<'_, 'a>,
) {
    if is_ignored(siblings, index, f) {
        write_verbatim(block.span(), f);
        return;
    }
    match block {
        Block::Paragraph(p) if python_block::is_python_block(p, f) => {
            python_block::write_python_block(p, f);
        }
        Block::Paragraph(p) => {
            let after_checkbox = matches!(parent, Parent::ListItem { after_checkbox: true, .. });
            let parent = inline::InlineParent {
                paragraph: true,
                first_in_container: matches!(parent, Parent::Container { .. }) && index == 0,
                first_in_document: front_matter_risk(parent, siblings, index, f),
                after_checkbox,
                ..inline::InlineParent::default()
            };
            f.context().behind_checkbox().set(after_checkbox);
            inline::write_inlines(&p.children, parent, f);
            f.context().behind_checkbox().set(false);
        }
        Block::Heading(h) => write_heading(h, front_matter_risk(parent, siblings, index, f), f),
        Block::ThematicBreak(_) => write_thematic_break(index, parent, f),
        Block::CodeBlock(c) => code::write_code_block(c, f),
        Block::HtmlBlock(h) => {
            let is_last_in_root = parent == Parent::Root && index + 1 == siblings.len();
            let after_list = index > 0 && matches!(siblings[index - 1], Block::List(_));
            write_html_block(h, is_last_in_root, after_list, f);
        }
        Block::Blockquote(q) => blockquote::write_blockquote(q, f),
        Block::List(l) => list::write_list(l, siblings, index, f),
        Block::Definition(d) => link::write_definition(d, f),
        Block::MathBlock(m) => write_math_block(m, f),
        Block::Liquid(l) => write_liquid_block(l, f),
        Block::ContainerDirective(d) => {
            // Fence lines are verbatim (dialects disagree on their grammar); children are markdown.
            // A blank line after the opener / before the closer stays (Docusaurus style).
            let blank_between = |a: u32, b: u32| f.context().has_blank_between(a, b);
            // A list item without empty lines gets none from a directive in it
            let tight = match parent {
                Parent::ListItem { loose, .. } => !loose,
                Parent::Container { .. } => f.context().in_tight_item().get(),
                Parent::Root => false,
            } && !blank_between(d.opening.end, d.span.end);
            let after_opening = d.children.first().is_some_and(|first| {
                blank_between(d.opening.end, first.span().start)
                    || !tight && ends_directive_line(first, f)
            });
            let before_closing = d.closing.is_some_and(|closing| {
                let before = d.children.last().map_or(d.opening.end, |last| last.span().end);
                let continues_opening = !after_opening
                    && matches!(d.children.as_slice(), [Block::CodeBlock(code)] if matches!(code.kind, CodeBlockKind::Indented));
                blank_between(before, closing.start)
                    || !tight && !continues_opening && ends_before_directive_line(&d.children)
            });
            let lazy = d
                .closing
                .filter(|_| !before_closing)
                .and_then(|closing| Some((last_list_paragraph_end(&d.children)?, closing)));
            let enclosing = f.context().lazy_closing_fence().replace(lazy);
            let ends = f.context().directive_ends();
            let next = ends.get(ends.partition_point(|&end| end < d.opening.end));
            let before_end = d.children.is_empty()
                && !before_closing
                && next.is_some_and(|&end| {
                    let gap = f.context().source_text().slice_range(d.opening.end, end);
                    gap.matches('\n').count() == 1
                });
            write_directive_line(d.opening, d.children.first(), before_end, f);
            if !d.children.is_empty() {
                super::write_gap(after_opening, f);
                let inner = Parent::Container { top_level: parent.is_top_level() };
                let source = &f.context().source_text().as_str()[..d.opening.start as usize];
                let line = &source[source.rfind('\n').map_or(0, |at| at + 1)..];
                let column = line.bytes().fold(0, |column, byte| {
                    column + if byte == b'\t' { 4 - column % 4 } else { 1 }
                });
                let outer = f.context().in_directive().get();
                let opening = f.context().slice(d.opening);
                let colons = opening.len() - opening.trim_start_matches(':').len();
                f.context().in_directive().set(Some(DirectiveAround {
                    column,
                    quotes: f.context().quotes(),
                    colons: outer.map_or(colons, |outer| outer.colons.min(colons)),
                }));
                let outer_tight = f.context().in_tight_item().replace(tight);
                write_blocks(&d.children, inner, f);
                f.context().in_directive().set(outer);
                f.context().in_tight_item().set(outer_tight);
            }
            let unprinted = f.context().lazy_closing_fence().replace(enclosing);
            let printed_in_list = lazy.is_some() && unprinted.is_none();
            if let Some(closing) = d.closing.filter(|_| !printed_in_list) {
                super::write_gap(before_closing, f);
                write_directive_line(closing, siblings.get(index + 1), false, f);
            }
        }
        Block::Table(t) => table::write_table(t, f),
        Block::FootnoteDefinition(d) => write_footnote_definition(d, f),
        // MDX stays verbatim
        Block::MdxEsm(_) | Block::MdxExpression(_) | Block::MdxJsx(_) => {
            write_verbatim(block.span(), f);
        }
    }
}

fn ends_directive_line(first: &Block<'_>, f: &MarkdownFormatter<'_, '_>) -> bool {
    match first {
        Block::Blockquote(_) | Block::Table(_) | Block::MathBlock(_) => true,
        Block::CodeBlock(code) => matches!(code.kind, CodeBlockKind::Fenced { .. }),
        Block::Heading(heading) => matches!(heading.kind, HeadingKind::Atx),
        Block::ThematicBreak(rule) => !f.context().slice(rule.span).trim_start().starts_with('-'),
        Block::List(list) => list.children.first().is_some_and(|item| {
            !item.children.is_empty()
                && (matches!(list.marker, ListMarker::Bullet { .. })
                    || lexical::ordered_number(f.context().slice(item.marker)) == Some(1))
        }),
        _ => false,
    }
}

fn ends_before_directive_line(blocks: &[Block<'_>]) -> bool {
    let Some((last, before)) = blocks.split_last() else { return false };
    match last {
        Block::CodeBlock(_) | Block::Heading(_) | Block::ThematicBreak(_) | Block::MathBlock(_) => {
            true
        }
        Block::ContainerDirective(d) => {
            d.closing.is_none() && ends_before_directive_line(&d.children)
        }
        Block::Definition(_) => {
            before.last().is_some_and(|block| !matches!(block, Block::Definition(_)))
        }
        _ => false,
    }
}

/// `line` as written, apart from its trailing spaces: two or more stay where a reader without directives
/// sees a hard break, before a line that continues the paragraph (`before_end`: the directive's own end).
fn write_directive_line(
    line: Span,
    next: Option<&Block<'_>>,
    before_end: bool,
    f: &mut MarkdownFormatter<'_, '_>,
) {
    let raw = f.context().slice(line).trim_end_matches('\n');
    let printed = raw.trim_end_matches([' ', '\t']);
    write!(f, text(printed));
    let breaks = raw[printed.len()..].len() > 1
        && raw[printed.len()..].bytes().all(|b| b == b' ')
        && (before_end
            || next.is_some_and(|next| {
                let is_text = match next {
                    Block::Paragraph(_) | Block::Definition(_) | Block::ContainerDirective(_) => {
                        true
                    }
                    // Only a list from number 1 ends a paragraph
                    Block::List(list) => {
                        matches!(list.marker, ListMarker::Ordered { .. })
                            && list::marker_number(&list.children[0], f) != 1
                    }
                    Block::CodeBlock(code) => matches!(code.kind, CodeBlockKind::Indented),
                    Block::HtmlBlock(html) => html.kind == 7,
                    Block::Heading(heading) => !matches!(heading.kind, HeadingKind::Atx),
                    _ => false,
                };
                is_text && !f.context().has_blank_between(line.end, next.span().start)
            }));
    if breaks {
        write!(f, token("  "));
    }
}

fn last_list_paragraph_end(blocks: &[Block<'_>]) -> Option<u32> {
    let Block::List(list) = blocks.last()? else { return None };
    let item = list.children.last()?;
    match item.children.last()? {
        Block::Paragraph(paragraph) => Some(paragraph.span.end),
        _ => None,
    }
}

/// `siblings[index]` is the document's first block,
/// and printed from its first line on it would be read as front matter on the next parse:
/// `spec::parse_front_matter` closes it on the source's later lines,
/// or a `---` thematic break sibling closes it once printed.
fn front_matter_risk(
    parent: Parent,
    siblings: &[Block<'_>],
    index: usize,
    f: &MarkdownFormatter<'_, '_>,
) -> bool {
    if parent != Parent::Root || index != 0 || f.context().has_front_matter() {
        return false;
    }
    let source = f.context().source_text().as_str();
    let head = &source[siblings[0].span().start as usize..];
    parse_page_front_matter(head).is_some()
        || (head.starts_with("---")
            && siblings.iter().skip(1).any(|b| matches!(b, Block::ThematicBreak(_))))
}

/// ATX headings normalize to `#`s + one space;
/// setext headings keep their underline verbatim (length included).
fn write_heading<'a>(
    heading: &'a Heading<'a>,
    first_in_document: bool,
    f: &mut MarkdownFormatter<'_, 'a>,
) {
    match &heading.kind {
        HeadingKind::Atx => {
            const HASHES: &str = "######";
            // `space` dies at the line break, so an empty heading is just its `#`s
            write!(f, [text(&HASHES[..usize::from(heading.level)]), space()]);
            // An ATX heading never wraps
            with_depth(f, MarkdownFormatContext::no_wrap_depth, |f| {
                inline::write_inlines(&heading.children, inline::InlineParent::default(), f);
            });
        }
        HeadingKind::Setext { underline, .. } => {
            // Multi-line like a paragraph: its source lines get the paragraph's line rules
            let parent = inline::InlineParent {
                paragraph: true,
                first_in_document,
                ..inline::InlineParent::default()
            };
            inline::write_inlines(&heading.children, parent, f);
            let raw = f.context().slice(*underline);
            write!(f, [hard_line_break(), text(raw.trim_end())]);
        }
    }
}

/// `[^label]: ` + content, aligned by 4.
/// A lone paragraph that prints as one line stays on the label's line (under `always` the group decides),
/// anything else starts on the next line (DIVERGENCES.md#footnote-kept-line-break).
fn write_footnote_definition<'a>(
    def: &'a FootnoteDefinition<'a>,
    f: &mut MarkdownFormatter<'_, 'a>,
) {
    write!(f, [token("[^"), text(f.context().slice(def.label)), token("]:")]);
    let children = &def.children;
    // `[^1]:` alone is a definition without content
    let [first_child, ..] = children.as_slice() else { return };
    let parent = Parent::Container { top_level: false };
    f.context().enter_container(Container::Indent(4));
    let first = format_with(|f| write_block(first_child, children, 0, parent, f)).memoized();
    let on_label_line = matches!(children.as_slice(), [Block::Paragraph(_)])
        && f.options().prose_wrap != ProseWrap::Always
        && !first.inspect(f).will_break();
    let body = format_with(|f| {
        if on_label_line {
            write!(f, [space(), first]);
        } else {
            write!(f, group(&format_args!(soft_line_break_or_space(), first)));
        }
        for index in 1..children.len() {
            write_gap(children, index, parent, f);
            write_block(&children[index], children, index, parent, f);
        }
    });
    // Also on the label's line: the 4-space guard of a block-start-looking line counts from the content column
    write!(f, space_align(4, &mark_as_root(&body)));
    f.context().leave_container();
}

/// `---`, except inside a list
/// (alternating with `***` by the list's sibling parity so the marker never collides with a bullet)
/// and as the first block of a document without front matter (`***`, so it never reads as front matter).
fn write_thematic_break(index: usize, parent: Parent, f: &mut MarkdownFormatter<'_, '_>) {
    let frame = f.context().lists().borrow().last().copied();
    let star = match frame {
        None => index == 0 && parent == Parent::Root && !f.context().has_front_matter(),
        Some(frame) => !frame.alternate_marker,
    };
    write!(f, token(if star { "***" } else { "---" }));
}

/// HTML blocks are verbatim, line by line.
///
/// Comments re-indent at the current indention;
/// anything else goes through literal lines anchored at the current indention, which keep a line's trailing whitespace.
fn write_html_block<'a>(
    html: &'a HtmlBlock<'a>,
    is_last_in_root: bool,
    after_list: bool,
    f: &mut MarkdownFormatter<'_, 'a>,
) {
    let mut value = join_pieces(&html.lines, f);
    if is_last_in_root {
        value = value.trim_end_matches(['\n', ' ', '\t']);
    }
    if after_list {
        let indent = value.len() - value.trim_start_matches(' ').len();
        value = &value[indent.saturating_sub(1)..];
    }
    if is_html_comment(value) {
        write_indented_lines(value, f);
        return;
    }
    value = value.trim_end_matches([' ', '\t']);
    // micromark keeps the closing line ending as content in a few shapes (`HtmlBlock::trailing_newline`);
    // Prettier prints it, and the block gains a line on every pass. It is not printed.
    write!(
        f,
        mark_as_root(&format_with(|f| {
            let lines: Vec<&str> = value.split('\n').collect();
            let last = lines.len() - 1;
            for (i, line) in lines.into_iter().enumerate() {
                if i > 0 {
                    write!(f, literal_line_break());
                }
                if !line.is_empty() {
                    write!(f, text(line));
                } else if i < last {
                    write!(f, token(""));
                }
            }
        }))
    );
}

/// `$$` fences are normalized; the content is verbatim.
fn write_math_block<'a>(math: &'a MathBlock<'a>, f: &mut MarkdownFormatter<'_, 'a>) {
    if is_open_math(math, f.context().source_text().as_str()) {
        write_open_math(math, f);
        return;
    }
    write!(f, token("$$"));
    if let Some(meta) = math.meta {
        let raw = f.context().slice(meta);
        write!(f, [token(" "), text(raw)]);
    }
    write!(f, hard_line_break());
    if !math.lines.is_empty() {
        write_indented_lines(join_pieces(&math.lines, f), f);
        // As for code: a trailing blank line must survive
        // (`hard_line_break` would print nothing after it)
        write!(f, exact_line_breaks(1));
    }
    write!(f, token("$$"));
}

fn write_open_math<'a>(math: &'a MathBlock<'a>, f: &mut MarkdownFormatter<'_, 'a>) {
    let source = f.context().slice(math.span);
    let first = source.lines().next().unwrap_or(source);
    write!(f, text(first.trim_end()));
    let lines = join_pieces(&math.lines, f).trim_end();
    if !lines.is_empty() {
        write!(f, hard_line_break());
        write_indented_lines(lines, f);
    }
}

/// A `{% %}` / `{{ }}` tag standing alone is verbatim, line by line.
fn write_liquid_block<'a>(liquid: &'a Liquid<'a>, f: &mut MarkdownFormatter<'_, 'a>) {
    write_indented_lines(join_pieces(&liquid.pieces, f), f);
}

/// Prettier's comment test for HTML values: `<!--` ... `-->` as the whole value.
pub fn is_html_comment(value: &str) -> bool {
    value.starts_with("<!--") && value.ends_with("-->")
}
