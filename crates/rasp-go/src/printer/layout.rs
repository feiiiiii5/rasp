use std::mem;

use crate::token::LONGEST_TOKEN;

use super::ESCAPE;

const TAB_WIDTH: usize = 8;
const PADDING: usize = 1;
const TABS: [u8; 64] = [b'\t'; 64];
const SPACES: [u8; 64] = [b' '; 64];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    Aligned,
    Marked,
    Measured,
}

#[derive(Clone, Copy, Debug, Default)]
struct Line {
    start: usize,
    indent: usize,
    first_cell: usize,
}

#[derive(Clone, Copy, Debug)]
struct Cell {
    end: usize,
    width: usize,
    hard: bool,
}

#[derive(Clone, Copy, Debug)]
struct Column {
    width: usize,
    discardable: bool,
}

impl Column {
    const EMPTY: Self = Self {
        width: 0,
        discardable: true,
    };

    fn include(&mut self, width: usize, hard: bool) {
        self.width = self.width.max(width + PADDING);
        self.discardable &= width == 0 && !hard;
    }

    const fn padded(self) -> usize {
        if self.discardable { 0 } else { self.width }
    }
}

#[derive(Debug)]
pub(super) struct Layout {
    mode: Mode,
    out: Vec<u8>,
    text_end: usize,
    line: Line,
    lines: Vec<Line>,
    cells: Vec<Cell>,
    section: Section,
    size: usize,
    blanks: usize,
    is_uneven: bool,
}

#[derive(Debug, Default)]
struct Section {
    text: Vec<u8>,
    columns: Vec<Column>,
    open: Vec<usize>,
}

fn char_count(bytes: &[u8]) -> usize {
    bytes.iter().filter(|byte| (**byte & 0xC0) != 0x80).count()
}

fn push_repeated(out: &mut Vec<u8>, pattern: &[u8; 64], count: usize) {
    let mut left = count;
    while left > pattern.len() {
        out.extend_from_slice(pattern);
        left -= pattern.len();
    }
    out.extend_from_slice(&pattern[..left]);
}

fn section_base(lines: &[Line], cells: usize) -> usize {
    let ends = lines[1..].iter().map(|line| line.first_cell).chain([cells]);
    lines
        .iter()
        .zip(ends)
        .filter(|(line, end)| line.first_cell < *end)
        .map(|(line, _)| line.indent)
        .min()
        .unwrap_or(usize::MAX)
}

struct Row<'l> {
    line: Line,
    cells: &'l [Cell],
    end: usize,
}

impl Row<'_> {
    fn columns_after(&self, base: usize) -> usize {
        (self.line.indent + self.cells.len()).saturating_sub(base)
    }
}

fn rows<'l>(lines: &'l [Line], cells: &'l [Cell], end: usize) -> impl Iterator<Item = Row<'l>> {
    lines.iter().enumerate().map(move |(index, line)| {
        let next = lines.get(index + 1);
        Row {
            line: *line,
            cells: &cells[line.first_cell..next.map_or(cells.len(), |next| next.first_cell)],
            end: next.map_or(end, |next| next.start),
        }
    })
}

impl Section {
    fn follow(&mut self, columns: usize, next: &mut usize) {
        self.open.truncate(columns);
        while self.open.len() < columns {
            self.open.push(*next);
            *next += 1;
        }
    }

    fn measure(&mut self, lines: &[Line], cells: &[Cell], base: usize) {
        self.columns.clear();
        self.open.clear();
        let mut next = 0;
        for row in rows(lines, cells, 0) {
            self.follow(row.columns_after(base), &mut next);
            self.columns.resize(next, Column::EMPTY);
            let (indents, columns) = self.open.split_at(row.line.indent.saturating_sub(base));
            for column in indents {
                self.columns[*column].include(0, true);
            }
            for (column, cell) in columns.iter().zip(row.cells) {
                self.columns[*column].include(cell.width, cell.hard);
            }
        }
    }

    fn write(&mut self, out: &mut Vec<u8>, lines: &[Line], cells: &[Cell], base: usize) {
        let origin = lines[0].start;
        let text = mem::take(&mut self.text);
        self.open.clear();
        let mut next = 0;
        for row in rows(lines, cells, origin + text.len()) {
            let columns = row.columns_after(base);
            self.follow(columns, &mut next);
            let start = row.line.start - origin;
            let line = &text[start..row.end - origin];
            if columns == 0 {
                out.extend_from_slice(line);
                continue;
            }
            self.write_row(out, line, &row, base);
        }
        self.text = text;
    }

    fn write_row(&self, out: &mut Vec<u8>, line: &[u8], row: &Row<'_>, base: usize) {
        let ends_line = line.last() == Some(&b'\n');
        let content = &line[..line.len() - usize::from(ends_line)];
        if content.len() > row.line.indent {
            let indent = row.line.indent;
            push_repeated(out, &TABS, indent.min(base));
            let (indents, columns) = self.open.split_at(indent.saturating_sub(base));
            for column in indents {
                let width = self.columns[*column].padded();
                push_repeated(out, &TABS, width.div_ceil(TAB_WIDTH));
            }
            let mut written = indent;
            let mut only_blanks = true;
            for (column, cell) in columns.iter().zip(row.cells) {
                let end = (cell.end - row.line.start).min(content.len());
                if end > written {
                    only_blanks = false;
                    out.extend_from_slice(&content[written..end]);
                    written = end;
                }
                if written == content.len() {
                    break;
                }
                let width = self.columns[*column].padded();
                if only_blanks {
                    push_repeated(out, &TABS, width.div_ceil(TAB_WIDTH));
                } else {
                    push_repeated(out, &SPACES, width.saturating_sub(cell.width));
                }
            }
            out.extend_from_slice(&content[written..]);
        }
        if ends_line {
            out.push(b'\n');
        }
    }
}

impl Layout {
    pub(super) fn new(mode: Mode, capacity: usize) -> Self {
        Self {
            mode,
            out: Vec::with_capacity(capacity),
            text_end: 0,
            line: Line::default(),
            lines: Vec::new(),
            cells: Vec::new(),
            section: Section::default(),
            size: 0,
            blanks: 0,
            is_uneven: false,
        }
    }

    pub(super) const fn is_empty(&self) -> bool {
        self.out.is_empty() && self.cells.is_empty() && self.size == 0 && self.blanks == 0
    }

    pub(super) const fn len(&self) -> usize {
        self.out.len()
    }

    pub(super) const fn size(&self) -> usize {
        self.size
    }

    pub(super) fn is_marked(&self) -> bool {
        self.mode == Mode::Marked
    }

    pub(super) const fn is_even(&self) -> bool {
        !self.is_uneven && self.line.start == self.out.len()
    }

    pub(super) fn indent(&mut self, count: usize) {
        match self.mode {
            Mode::Aligned => {
                self.is_uneven |= count > 0;
                self.line.indent += count;
                push_repeated(&mut self.out, &TABS, count);
            }
            Mode::Marked => push_repeated(&mut self.out, &TABS, count),
            Mode::Measured => self.blanks += count,
        }
    }

    pub(super) fn indent_blank_line(&mut self, count: usize) {
        if self.mode == Mode::Aligned {
            self.is_uneven |= count > 0;
            self.line.indent += count;
        } else {
            self.indent(count);
        }
    }

    pub(super) fn blank(&mut self) {
        if self.mode == Mode::Measured {
            self.blanks += 1;
        } else {
            self.out.push(b' ');
        }
    }

    pub(super) fn text(&mut self, text: &[u8]) {
        if self.mode == Mode::Measured {
            self.size += mem::take(&mut self.blanks) + text.len();
            return;
        }
        self.out.extend_from_slice(text);
        self.text_end = self.out.len();
    }

    pub(super) fn short_text(&mut self, padded: &[u8; LONGEST_TOKEN], length: usize) {
        if self.mode == Mode::Measured {
            self.size += mem::take(&mut self.blanks) + length;
            return;
        }
        self.text_end = self.out.len() + length;
        self.out.extend_from_slice(padded);
        self.out.truncate(self.text_end);
    }

    pub(super) fn escaped(&mut self, text: &[u8]) {
        if self.mode == Mode::Marked {
            self.out.push(ESCAPE);
            self.out.extend_from_slice(text);
            self.out.push(ESCAPE);
        } else {
            self.text(text);
        }
    }

    pub(super) fn end_cell(&mut self, hard: bool) {
        match self.mode {
            Mode::Aligned => {
                self.is_uneven = true;
                let start = self.cell_start();
                self.cells.push(Cell {
                    end: self.out.len(),
                    width: char_count(&self.out[start..]),
                    hard,
                });
            }
            Mode::Marked => self.out.push(if hard { b'\t' } else { b'\x0B' }),
            Mode::Measured => self.blanks += 1,
        }
    }

    fn cell_start(&self) -> usize {
        match self.cells.last() {
            Some(cell) if self.cells.len() > self.line.first_cell => cell.end,
            _ => self.line.start + self.line.indent,
        }
    }

    pub(super) fn newline(&mut self, ends_section: bool) {
        match self.mode {
            Mode::Aligned => self.end_line(ends_section),
            Mode::Marked => self.out.push(if ends_section { b'\x0C' } else { b'\n' }),
            Mode::Measured => {}
        }
    }

    fn end_line(&mut self, ends_section: bool) {
        self.out.truncate(self.text_end);
        self.out.push(b'\n');
        self.text_end = self.out.len();
        let line = self.line;
        let ends_section = ends_section || line.indent == 0 && line.first_cell == self.cells.len();
        if !ends_section {
            self.lines.push(line);
        } else if self.cells.is_empty() {
            self.lines.clear();
        } else {
            self.lines.push(line);
            self.align();
        }
        self.line = Line {
            start: self.out.len(),
            indent: 0,
            first_cell: self.cells.len(),
        };
    }

    fn align(&mut self) {
        let start = self.lines[0].start;
        self.section.text.clear();
        self.section.text.extend_from_slice(&self.out[start..]);
        self.out.truncate(start);
        let base = section_base(&self.lines, self.cells.len());
        self.section.measure(&self.lines, &self.cells, base);
        self.section
            .write(&mut self.out, &self.lines, &self.cells, base);
        self.lines.clear();
        self.cells.clear();
        self.text_end = self.out.len();
    }

    pub(super) fn finish(mut self) -> Vec<u8> {
        if self.mode == Mode::Aligned {
            if self.out.len() == self.cell_start() {
                if self.cells.len() > self.line.first_cell {
                    let _ = self.cells.pop();
                } else {
                    self.line.indent = self.line.indent.saturating_sub(1);
                }
            }
            self.out.truncate(self.text_end);
            if !self.cells.is_empty() {
                self.lines.push(self.line);
                self.align();
            }
        }
        self.out
    }

    pub(super) fn replay(marked: &[u8]) -> Self {
        let mut layout = Self::new(Mode::Aligned, marked.len());
        let mut rest = marked;
        while let Some((byte, after)) = rest.split_first() {
            rest = after;
            match *byte {
                ESCAPE => {
                    let length = memchr::memchr(ESCAPE, rest).unwrap_or(rest.len());
                    layout.text(&rest[..length]);
                    rest = rest.get(length + 1..).unwrap_or_default();
                }
                b'\t'
                    if layout.out.len() == layout.line.start + layout.line.indent
                        && layout.cells.len() == layout.line.first_cell =>
                {
                    layout.indent(1);
                }
                b'\t' => layout.end_cell(true),
                b'\x0B' => layout.end_cell(false),
                b'\n' => layout.newline(false),
                b'\x0C' => layout.newline(true),
                b' ' => layout.blank(),
                _ => layout.text(&[*byte]),
            }
        }
        layout
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::printer::tabwriter;

    struct Random(u64);

    impl Random {
        fn below(&mut self, limit: u64) -> u64 {
            self.0 = self
                .0
                .wrapping_mul(0x5851_F42D_4C95_7F2D)
                .wrapping_add(0x1405_7B7E_F767_814F);
            (self.0 >> 33) % limit
        }
    }

    fn marked_line(random: &mut Random, out: &mut Vec<u8>) {
        for _ in 0..random.below(4) {
            out.push(b'\t');
        }
        for _ in 0..random.below(5) {
            match random.below(8) {
                0 => out.push(b' '),
                1 => out.extend_from_slice("\u{e9}\u{4e16}".as_bytes()),
                2 => out.extend_from_slice(b"\xFF// a \t b \xFF"),
                3 => out.extend_from_slice(b"\xFF`x\n\t y`\xFF"),
                size => out.extend((0..size * 3).map(|_| b'x')),
            }
            match random.below(5) {
                0 => {}
                1 => out.push(b'\t'),
                2 => out.push(b' '),
                _ => out.push(b'\x0B'),
            }
        }
    }

    #[test]
    fn aligned_text_is_the_same_as_the_text_of_a_full_tab_writer() {
        let mut random = Random(7);
        for case in 0..20_000 {
            let mut marked = Vec::new();
            for _ in 0..=random.below(9) {
                marked_line(&mut random, &mut marked);
                marked.push(if random.below(6) == 0 { b'\x0C' } else { b'\n' });
            }
            let aligned = String::from_utf8(Layout::replay(&marked).finish());
            assert_eq!(
                aligned.as_deref(),
                Ok(tabwriter::align(&marked).as_str()),
                "case {case}: {marked:?}"
            );
        }
    }

    #[test]
    fn a_measured_line_has_the_size_of_its_text_without_trailing_blanks() {
        let mut layout = Layout::new(Mode::Measured, 0);
        assert!(layout.is_empty());
        layout.text(b"ab");
        layout.blank();
        layout.end_cell(false);
        layout.escaped(b"cd");
        layout.blank();
        assert_eq!(layout.size(), 6);
    }
}
