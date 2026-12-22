#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Pos(pub u32);

impl Pos {
    pub const NONE: Self = Self(0);

    pub const fn is_valid(self) -> bool {
        self.0 != 0
    }

    pub const fn from_offset(offset: usize) -> Self {
        Self(offset as u32 + 1)
    }

    pub const fn offset(self) -> usize {
        self.0.saturating_sub(1) as usize
    }

    #[must_use]
    pub const fn plus(self, bytes: usize) -> Self {
        Self(self.0 + bytes as u32)
    }

    #[must_use]
    pub const fn minus(self, bytes: usize) -> Self {
        Self(self.0.saturating_sub(bytes as u32))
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
}

impl Lines {
    pub fn new(src: &str) -> Self {
        let mut starts = Vec::with_capacity(src.len() / 28 + 1);
        starts.push(0);
        starts.extend(memchr::memchr_iter(b'\n', src.as_bytes()).map(|newline| newline as u32 + 1));
        if starts.len() > 1 && starts.last() == Some(&(src.len() as u32)) {
            let _ = starts.pop();
        }
        Self {
            starts,
            size: src.len() as u32,
        }
    }

    pub const fn count(&self) -> usize {
        self.starts.len()
    }

    pub fn index(&self, pos: Pos) -> usize {
        let offset = pos.offset() as u32;
        self.starts.partition_point(|start| *start <= offset) - 1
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
        pos.is_valid() && pos.0 <= self.size + 1
    }

    pub fn range(&self, index: usize) -> (u32, u32) {
        (
            self.starts[index],
            self.starts.get(index + 1).copied().unwrap_or(u32::MAX),
        )
    }

    pub fn start(&self, line: i32) -> Pos {
        Pos(self.starts[line as usize - 1] + 1)
    }

    pub fn merge(&mut self, line: i32) {
        let _ = self.starts.remove(line as usize);
    }
}
