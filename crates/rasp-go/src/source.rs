use std::cmp::Ordering;
use std::hash::{Hash, Hasher};

const LINE_SHIFT: u32 = 32;
const UNKNOWN_LINE: u32 = 0;

#[derive(Clone, Copy, Debug, Default)]
pub struct Pos(u64);

impl PartialEq for Pos {
    fn eq(&self, other: &Self) -> bool {
        self.rank() == other.rank()
    }
}

impl Eq for Pos {}

impl PartialOrd for Pos {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Hash for Pos {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.rank().hash(state);
    }
}

impl Ord for Pos {
    fn cmp(&self, other: &Self) -> Ordering {
        self.rank().cmp(&other.rank())
    }
}

impl Pos {
    pub const NONE: Self = Self(0);
    pub const LAST: Self = Self(u32::MAX as u64);

    const fn rank(self) -> u32 {
        self.0 as u32
    }

    const fn known_line(self) -> u32 {
        (self.0 >> LINE_SHIFT) as u32
    }

    pub const fn is_valid(self) -> bool {
        self.rank() != 0
    }

    pub const fn on_line(offset: usize, line: u32) -> Self {
        Self((line as u64) << LINE_SHIFT | (offset as u64 + 1))
    }

    pub const fn from_offset(offset: usize) -> Self {
        Self::on_line(offset, UNKNOWN_LINE)
    }

    pub const fn offset(self) -> usize {
        self.rank().saturating_sub(1) as usize
    }

    #[must_use]
    pub const fn plus(self, bytes: usize) -> Self {
        Self(self.0 + bytes as u64)
    }

    #[must_use]
    pub const fn after(self, bytes: usize) -> Self {
        Self((self.rank() + bytes as u32) as u64)
    }

    #[must_use]
    pub const fn before(self, bytes: usize) -> Self {
        Self(self.rank().saturating_sub(bytes as u32) as u64)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Position {
    pub offset: i32,
    pub line: i32,
    pub column: i32,
}

impl Position {
    pub const fn is_valid(self) -> bool {
        self.line > 0
    }
}

#[derive(Debug)]
pub struct Lines {
    starts: Vec<u32>,
    size: u32,
    formfeeds: bool,
    renumbered: u32,
}

impl Lines {
    pub const NONE: &'static Self = &Self {
        starts: Vec::new(),
        size: 0,
        formfeeds: false,
        renumbered: 0,
    };

    pub fn new(src: &str) -> Self {
        let mut starts = Vec::with_capacity(src.len() / 28 + 2);
        starts.push(0);
        Self {
            starts,
            size: src.len() as u32,
            formfeeds: memchr::memchr(b'\x0C', src.as_bytes()).is_some(),
            renumbered: 0,
        }
    }

    pub fn start_at(&mut self, offset: usize) {
        if offset < self.size as usize {
            self.starts.push(offset as u32);
        }
    }

    pub fn start_after_newlines(&mut self, text: &[u8], offset: usize) {
        self.starts
            .extend(memchr::memchr_iter(b'\n', text).map(|newline| (offset + newline + 1) as u32));
    }

    pub const fn has_formfeeds(&self) -> bool {
        self.formfeeds
    }

    pub const fn count(&self) -> usize {
        self.starts.len()
    }

    fn after(&self, offset: u32, from: usize) -> usize {
        from + self.starts[from..].partition_point(|start| *start <= offset)
    }

    pub fn index(&self, pos: Pos) -> usize {
        self.after(pos.offset() as u32, 0) - 1
    }

    pub const fn known_index(&self, pos: Pos) -> Option<usize> {
        if pos.rank() <= self.renumbered {
            return None;
        }
        (pos.known_line() as usize).checked_sub(1)
    }

    pub fn index_near(&self, pos: Pos, hint: usize) -> usize {
        let offset = pos.offset() as u32;
        let hint = hint.min(self.count() - 1);
        if offset < self.starts[hint] {
            return self.starts[..hint].partition_point(|start| *start <= offset) - 1;
        }
        let mut step = 1;
        while hint + step < self.starts.len() && self.starts[hint + step] <= offset {
            step *= 2;
        }
        let from = hint + step / 2;
        let to = (hint + step).min(self.starts.len());
        from + self.starts[from..to].partition_point(|start| *start <= offset) - 1
    }

    pub fn line(&self, pos: Pos) -> i32 {
        if self.contains(pos) {
            self.index(pos) as i32 + 1
        } else {
            0
        }
    }

    pub fn position(&self, pos: Pos) -> Position {
        if !self.contains(pos) {
            return Position::default();
        }
        self.position_at(pos, self.index(pos))
    }

    pub fn position_at(&self, pos: Pos, index: usize) -> Position {
        let offset = pos.offset() as i32;
        Position {
            offset,
            line: index as i32 + 1,
            column: offset - self.starts[index] as i32 + 1,
        }
    }

    pub const fn contains(&self, pos: Pos) -> bool {
        pos.is_valid() && pos.rank() <= self.size + 1
    }
}

pub(crate) struct MergedLines<'l> {
    lines: &'l mut Lines,
    first: Vec<u32>,
    last: Vec<u32>,
}

impl<'l> MergedLines<'l> {
    pub(crate) const fn new(lines: &'l mut Lines) -> Self {
        Self {
            lines,
            first: Vec::new(),
            last: Vec::new(),
        }
    }

    pub(crate) const fn count(&self) -> usize {
        self.lines.count()
    }

    pub(crate) fn line(&mut self, pos: Pos) -> usize {
        self.first_of(self.lines.index(pos))
    }

    pub(crate) fn start(&self, line: usize) -> Pos {
        Pos::from_offset(self.lines.starts[line] as usize)
    }

    pub(crate) fn next(&self, line: usize) -> usize {
        self.last.get(line).map_or(line, |last| *last as usize) + 1
    }

    pub(crate) fn merge_next(&mut self, line: usize) {
        if self.first.is_empty() {
            self.first = (0..self.count() as u32).collect();
            self.last = self.first.clone();
        }
        let next = self.next(line);
        self.first[next] = line as u32;
        self.last[line] = self.last[next];
    }

    pub(crate) fn apply(self, renumbered: usize) -> usize {
        let count = self.count();
        if self.first.is_empty() {
            return 0;
        }
        self.lines.renumbered = renumbered as u32 + 1;
        let mut kept = 0;
        for line in 0..self.first.len() {
            if self.first[line] as usize == line {
                self.lines.starts[kept] = self.lines.starts[line];
                kept += 1;
            }
        }
        self.lines.starts.truncate(kept);
        count - kept
    }

    fn first_of(&mut self, line: usize) -> usize {
        let mut line = line;
        while let Some(first) = self.first.get(line).map(|first| *first as usize)
            && first != line
        {
            let skipped = self.first[first];
            self.first[line] = skipped;
            line = skipped as usize;
        }
        line
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = "a\nbb\n\nccc\ndd";

    fn table() -> Lines {
        let mut lines = Lines::new(TEXT);
        lines.start_after_newlines(TEXT.as_bytes(), 0);
        lines
    }

    #[test]
    fn every_way_to_find_a_line_agrees() {
        let lines = table();
        assert_eq!(lines.count(), 5);
        for offset in 0..=TEXT.len() {
            let pos = Pos::from_offset(offset);
            let line = TEXT[..offset].matches('\n').count();
            assert_eq!(lines.index(pos), line);
            assert_eq!(lines.line(pos), line as i32 + 1);
            assert_eq!(lines.known_index(pos), None);
            assert_eq!(
                lines.known_index(Pos::on_line(offset, line as u32 + 1)),
                Some(line)
            );
            for hint in 0..8 {
                assert_eq!(lines.index_near(pos, hint), line);
            }
        }
    }

    #[test]
    fn positions_are_compared_by_offset_only() {
        assert_eq!(Pos::on_line(4, 2), Pos::from_offset(4));
        assert!(Pos::from_offset(5) > Pos::on_line(4, 2));
        assert_eq!(Pos::on_line(4, 2).after(1), Pos::from_offset(5));
        assert_eq!(Pos::on_line(4, 2).before(9), Pos::NONE);
    }

    #[test]
    fn merged_lines_leave_the_table_and_old_line_numbers_are_not_used() {
        let mut lines = table();
        let mut merged = MergedLines::new(&mut lines);
        merged.merge_next(1);
        merged.merge_next(1);
        assert_eq!(merged.line(Pos::from_offset(6)), 1);
        assert_eq!(merged.next(1), 4);
        assert_eq!(merged.apply(8), 2);
        assert_eq!(lines.count(), 3);
        assert_eq!(lines.known_index(Pos::on_line(7, 4)), None);
        assert_eq!(lines.index(Pos::from_offset(7)), 1);
        assert_eq!(lines.known_index(Pos::on_line(12, 3)), Some(2));
    }
}
