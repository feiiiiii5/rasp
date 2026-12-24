//! Markers normalize: bullets alternate `-` / `*`
//! and ordered delimiters `.` / `)` between adjacent sibling lists (so two lists stay two lists);
//! numbers renumber from the first item's
//! (all the same when the second item repeats `1`, "git-diff friendly").

use oxc_formatter_core::{
    builders::{dedent, hard_line_break, mark_as_root, space_align, text, token},
    write,
};
use oxc_markdown_parser::{
    ast::{Block, CodeBlockKind, List, ListItem, ListMarker, TaskCheckbox},
    lexical,
};

use crate::context::{Container, ListFrame};

use super::{MarkdownFormatter, block, column_of, format_with, python_block, write_gap};

fn is_ordered(list: &List<'_>) -> bool {
    matches!(list.marker, ListMarker::Ordered { .. })
}

fn is_indented_code(block: &Block<'_>) -> bool {
    matches!(block, Block::CodeBlock(code) if matches!(code.kind, CodeBlockKind::Indented))
}

/// The maximum number CommonMark parses as a list item number.
const MAXIMUM_ORDERED_LIST_MARKER: u64 = 999_999_999;

pub fn write_list<'a>(
    list: &'a List<'a>,
    siblings: &'a [Block<'a>],
    index: usize,
    f: &mut MarkdownFormatter<'_, 'a>,
) {
    let alternate_marker = uses_alternate_marker(list, siblings, index, f);
    let git_diff_friendly = has_git_diff_friendly_ordered_list(list, f);
    let next = siblings.get(index + 1);
    let aligned = is_aligned(list, next, f);
    let min_indent = required_indent(next, f).max(fence_indent(list, f));
    let indent_width = f.options().list_indent_width();
    let ordered = is_ordered(list);
    let start = list.children.first().map_or(1, |item| marker_number(item, f));

    f.context().lists().borrow_mut().push(ListFrame { alternate_marker, aligned });

    let mut previous_loose = false;
    for (i, item) in list.children.iter().enumerate() {
        if i > 0 {
            write_gap(previous_loose, f);
        }
        let loose = is_loose_item(item, list.children.get(i + 1), f);
        previous_loose = loose;
        let checkbox = match item.checkbox {
            Some(TaskCheckbox { checked: true, .. }) => "[x] ",
            Some(TaskCheckbox { checked: false, .. }) => "[ ] ",
            None => "",
        };

        let mut prefix = String::new();
        if ordered {
            let number = if i == 0 {
                start
            } else if git_diff_friendly {
                1
            } else {
                (start + i as u64).min(MAXIMUM_ORDERED_LIST_MARKER)
            };
            prefix.push_str(&number.to_string());
            prefix.push_str(if alternate_marker { ") " } else { ". " });
            if aligned {
                align_list_prefix(&mut prefix, indent_width);
            }
        } else {
            prefix.push_str(if alternate_marker { "* " } else { "- " });
        }
        pad_to_min_indent(&mut prefix, min_indent);

        // An empty item is just its marker (the printer never trims trailing whitespace).
        if item.children.is_empty() {
            let marker = f.allocator().alloc_concat_strs_array([&prefix, checkbox]);
            write!(f, text(marker.trim_end()));
            continue;
        }

        let prefix: &'a str = f.allocator().alloc_str(&prefix);
        write!(f, text(prefix));

        f.context().enter_container(Container::Indent(prefix.len()));
        let directive = f.context().in_directive().take();
        let body = format_with(|f| write_list_item(item, checkbox, prefix.len(), loose, f));
        // The item's content column is the root that verbatim continuation lines return to.
        // Its columns are syntax, spaces under `useTabs` too (see `space_align`).
        write!(f, space_align(prefix.len(), &mark_as_root(&body)));
        f.context().in_directive().set(directive);
        f.context().leave_container();
    }

    f.context().lists().borrow_mut().pop();
}

fn write_list_item<'a>(
    item: &'a ListItem<'a>,
    checkbox: &'static str,
    list_prefix_len: usize,
    loose: bool,
    f: &mut MarkdownFormatter<'_, 'a>,
) {
    write!(f, token(checkbox));

    // Non-first children (and a first child that is a list) sit `tabWidth - prefix` further in,
    // capped at 3 (4+ would read as indented code).
    let indent_width = f.options().list_indent_width();
    let alignment = indent_width.saturating_sub(list_prefix_len).min(3);
    let parent = block::Parent::ListItem { loose, after_checkbox: false };

    let mut next = 0;
    for (i, child) in item.children.iter().enumerate() {
        if i < next {
            continue;
        }
        if i > 0 {
            let blank = block::double_gap(&item.children, i, parent, f);
            // A type 7 HTML block right after a paragraph starts on a lazy line
            // (micromark's quirk, oxc-markdown-parser DIVERGENCES.md): that line stays in the parent's column,
            // the block's other lines are in the item (DIVERGENCES.md#lazy-html-block)
            let lazy_html = matches!(
                (&item.children[i - 1], child),
                (Block::Paragraph(_), Block::HtmlBlock(h)) if h.kind == 7
            );
            if lazy_html && !blank {
                write!(f, dedent(&hard_line_break()));
            } else if !python_block::write_inner_gap(&item.children, i, f)
                && !block::write_hard_break_beside_tag(&item.children, i, f)
            {
                write_gap(blank, f);
            }
        }
        let kept = block::definition_end(&item.children, i, f);
        next = kept.unwrap_or(i) + 1;
        // The first block follows the checkbox on its line: its first line is not a line start
        let child_parent = if i == 0 && !checkbox.is_empty() {
            block::Parent::ListItem { loose, after_checkbox: true }
        } else {
            parent
        };
        let body = format_with(|f| match kept {
            Some(end) => {
                let source = f.context().source_text().as_str();
                let column = if i == 0 && !checkbox.is_empty() {
                    column_of(source, item.marker.end) + usize::from(item.padding)
                } else {
                    column_of(source, child.span().start)
                };
                block::write_kept_blocks(&item.children[i..=end], column, f);
            }
            None => block::write_block(child, &item.children, i, child_parent, f),
        });
        if i > 0
            && let Some(code) = python_block::inner_code(&item.children, i, f)
        {
            let source = f.context().source_text().as_str();
            let column = |index: usize| column_of(source, item.children[index].span().start);
            let before = column(i - 1).saturating_sub(column(0));
            let after = if i == 1 { 0 } else { alignment };
            python_block::write_inner_code(code, before, after, f);
            continue;
        }
        // An indented code block's content is whatever follows the item's content column + 4:
        // any extra alignment lands inside the code on the next parse.
        // See DIVERGENCES.md#list-html-block-alignment.
        // (Prettier's checkbox align before #19647, the same for prettier/prettier#19986)
        if is_indented_code(child) || matches!(child, Block::HtmlBlock(_)) {
            write!(f, body);
            continue;
        }
        // The first child (unless a list) sits right after the checkbox;
        // other children get the tab-width alignment.
        // `checkbox` is `[x] ` / `[ ] ` / empty, `alignment` is at most 3.
        if i == 0 && !matches!(child, Block::List(_)) {
            let width = if kept.is_some() { 0 } else { checkbox.len() };
            write!(f, space_align(width, &body));
        } else {
            f.context().child_offset().set(alignment);
            write!(f, [token(&"   "[..alignment]), space_align(alignment, &body)]);
            f.context().child_offset().set(0);
        }
    }
    let last_paragraph_offset = if item.children.len() == 1 { checkbox.len() } else { alignment };
    let lazy = f.context().lazy_closing_fence();
    if let Some((end, closing)) = lazy.get()
        && list_prefix_len <= 3
        && last_paragraph_offset == 0
        && matches!(item.children.last(), Some(Block::Paragraph(p)) if p.span.end == end)
    {
        lazy.set(None);
        write!(f, hard_line_break());
        super::write_verbatim(closing, f);
    }
}

/// Loose: spread, or a blank line before the next item.
fn is_loose_item(
    item: &ListItem<'_>,
    next: Option<&ListItem<'_>>,
    f: &MarkdownFormatter<'_, '_>,
) -> bool {
    item.spread
        || next.is_some_and(|next| f.context().has_blank_between(item.span.end, next.span.start))
}

/// Whether this list prints the alternate marker (`*` / `)`).
///
/// Adjacent lists of the same kind alternate markers so they stay separate lists.
/// A list kept verbatim (`prettier-ignore`) shows its own marker,
/// so when it opens the run the alternation continues from that marker rather than from the default.
fn uses_alternate_marker(
    list: &List<'_>,
    siblings: &[Block<'_>],
    index: usize,
    f: &MarkdownFormatter<'_, '_>,
) -> bool {
    let ordered = is_ordered(list);
    let same_kind = |block: &Block<'_>| matches!(block, Block::List(other) if matches!(other.marker, ListMarker::Ordered { .. }) == ordered);
    let mut start = index;
    while start > 0 && same_kind(&siblings[start - 1]) {
        start -= 1;
    }
    // Only the run's first list can be verbatim:
    // an ignore comment before any later one would sit between two lists and end the run.
    let first_alternate = match &siblings[start] {
        Block::List(first) if block::is_ignored(siblings, start, f) => match first.marker {
            ListMarker::Bullet { marker } => marker == b'*',
            ListMarker::Ordered { delimiter } => delimiter == b')',
        },
        _ => {
            !ordered
                && run_makes_rule(&siblings[start..], *b"-*", f)
                && !run_makes_rule(&siblings[start..], *b"*-", f)
        }
    };
    first_alternate ^ ((index - start) % 2 == 1)
}

fn run_makes_rule(run: &[Block<'_>], markers: [u8; 2], f: &MarkdownFormatter<'_, '_>) -> bool {
    run.iter()
        .map_while(|block| match block {
            Block::List(list) if !is_ordered(list) => Some(list),
            _ => None,
        })
        .zip(markers.iter().cycle())
        .any(|(list, marker)| list.children.iter().any(|item| item_makes_rule(item, *marker, f)))
}

fn item_makes_rule(item: &ListItem<'_>, marker: u8, f: &MarkdownFormatter<'_, '_>) -> bool {
    let Some(Block::Paragraph(paragraph)) = item.children.first() else {
        return false;
    };
    let line = f.context().slice(paragraph.span).lines().next().unwrap_or_default();
    item.checkbox.is_none()
        && line.bytes().filter(|byte| *byte == marker).count() >= 2
        && line.bytes().all(|byte| byte == marker || matches!(byte, b' ' | b'\t'))
}

/// The item's number, leading zeros dropped.
pub fn marker_number(item: &ListItem<'_>, f: &MarkdownFormatter<'_, '_>) -> u64 {
    lexical::ordered_number(f.context().slice(item.marker)).map_or(0, u64::from)
}

/// `1. 1. 1.` (or `0. 1. 1.`) numbering: every item keeps `1` so edits do not renumber the rest.
fn has_git_diff_friendly_ordered_list(list: &List<'_>, f: &MarkdownFormatter<'_, '_>) -> bool {
    if !is_ordered(list) || list.children.len() < 2 {
        return false;
    }
    if marker_number(&list.children[1], f) != 1 {
        return false;
    }
    if marker_number(&list.children[0], f) != 0 {
        return true;
    }
    list.children.get(2).is_some_and(|third| marker_number(third, f) == 1)
}

/// Whether ordered markers are padded to the tab width.
fn is_aligned(list: &List<'_>, next: Option<&Block<'_>>, f: &MarkdownFormatter<'_, '_>) -> bool {
    if list.children.is_empty() {
        return false;
    }
    // An unaligned ancestor list makes every descendant unaligned
    // (each frame carries its ancestors' verdict)
    if f.context().lists().borrow().last().is_some_and(|frame| !frame.aligned) {
        return false;
    }
    // Hard to align when followed by indented code
    if next.is_some_and(is_indented_code) {
        return false;
    }
    if !is_ordered(list) {
        return true;
    }
    // An item starting with indented code has its content column fixed at the marker plus one space:
    // padding the marker would land inside the code (`>2.     foo`,
    // where the code starts at a tab stop only because of the `>`).
    // See DIVERGENCES.md#ordered-marker-before-indented-code.
    if list.children.iter().any(|item| item.children.first().is_some_and(is_indented_code)) {
        return false;
    }

    let source = f.context().source_text().as_str();
    let item_start = |item: &ListItem<'_>| -> Option<usize> {
        item.children.first().map(|child| column_of(source, child.span().start))
    };
    let indent_width = f.options().list_indent_width();

    let wide = |item: &ListItem<'_>| {
        let after = source.as_bytes().get(item.marker.end as usize..).unwrap_or_default();
        item.padding > 1
            && !(after.first() == Some(&b'\t')
                && after.get(1).is_some_and(|next| !next.is_ascii_whitespace()))
    };

    let first = &list.children[0];
    if wide(first) {
        return true;
    }
    let Some(first_start) = item_start(first) else { return false };
    // `x % 0` is `NaN` in Prettier, never equal to 0
    let at_tab_stop = |column: usize| indent_width != 0 && column.is_multiple_of(indent_width);
    let Some(second) = list.children.get(1) else {
        return at_tab_stop(first_start);
    };
    if item_start(second) != Some(first_start) {
        return false;
    }
    if at_tab_stop(first_start) {
        return true;
    }
    wide(second)
}

/// Pads the prefix so the content starts at a tab stop
/// (never 4+ extra: that would be indented code).
fn align_list_prefix(prefix: &mut String, indent_width: usize) {
    if indent_width == 0 {
        return;
    }
    let rest = prefix.len() % indent_width;
    let additional = if rest == 0 { 0 } else { indent_width - rest };
    if additional < 4 {
        prefix.extend(std::iter::repeat_n(' ', additional));
    }
}

/// A list followed by an indented code block must indent its content deeper than the code
/// (4 + the code's own leading whitespace + 1), or the code would join the list.
fn required_indent(next: Option<&Block<'_>>, f: &MarkdownFormatter<'_, '_>) -> usize {
    let Some(Block::CodeBlock(code)) = next else { return 0 };
    if !matches!(code.kind, CodeBlockKind::Indented) {
        return 0;
    }
    let Some(first) = code.lines.first() else { return 0 };
    let raw = f.context().slice(first.span);
    let leading: usize = raw
        .bytes()
        .take_while(|b| matches!(b, b' ' | b'\t'))
        .map(|b| if b == b'\t' { 4 } else { 1 })
        .sum();
    4 + usize::from(first.padding) + leading + 1
}

/// In a directive, a `:::` line four columns deep in a list stays that deep, whatever it is part of:
/// in fewer columns it would close the directive around the list. A list in a list is that deep anyway.
fn fence_indent(list: &List<'_>, f: &MarkdownFormatter<'_, '_>) -> usize {
    let Some(around) = f.context().in_directive().get() else { return 0 };
    let source = f.context().source_text().as_str();
    let ends = f.context().directive_ends();
    let is_deep = |end: u32| {
        let start = source[..end as usize].rfind('\n').map_or(0, |at| at + 1);
        let (column, text) = python_block::indent_after_quotes(&source[start..], around.quotes);
        column >= around.column + 4
            && text.bytes().take_while(|&b| b == b':').count() >= around.colons
    };
    let holds_deep = |block: &Block<'_>| {
        let span = block.span();
        !matches!(block, Block::List(_))
            && ends[ends.partition_point(|&end| end < span.start)..]
                .iter()
                .take_while(|&&end| end < span.end)
                .any(|&end| is_deep(end))
    };
    // Moved, indented code would be read from another column the next time
    let starts_with_code =
        |item: &ListItem<'_>| item.children.first().is_some_and(is_indented_code);
    if list.children.iter().any(|item| item.children.iter().any(holds_deep))
        && !list.children.iter().any(starts_with_code)
    {
        4
    } else {
        0
    }
}

/// Pads the prefix to `min_indent`:
/// trailing spaces first (max 4), then leading spaces (max 3).
fn pad_to_min_indent(prefix: &mut String, min_indent: usize) {
    if prefix.len() >= min_indent {
        return;
    }
    let trimmed_len = prefix.trim_end().len();
    prefix.truncate(trimmed_len);
    let trailing = (min_indent - prefix.len()).min(4);
    prefix.extend(std::iter::repeat_n(' ', trailing));
    let leading = min_indent.saturating_sub(prefix.len()).min(3);
    if leading > 0 {
        prefix.insert_str(0, &" ".repeat(leading));
    }
}
