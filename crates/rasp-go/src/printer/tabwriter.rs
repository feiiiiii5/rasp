use std::mem;

use crate::printer::ESCAPE;

const TAB_WIDTH: usize = 8;
const PADDING: usize = 1;

#[derive(Clone, Copy, Default)]
struct Cell {
    size: usize,
    width: usize,
    hard: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Space,
    Escape,
    Text,
}

struct Trimmer {
    output: Vec<u8>,
    space: Vec<u8>,
    state: State,
}

impl Trimmer {
    fn newline(&mut self) {
        self.space.clear();
        self.state = State::Space;
        self.output.push(b'\n');
    }

    fn pad(&mut self, byte: u8, count: usize) {
        if count == 0 {
            return;
        }
        if self.state == State::Text {
            self.state = State::Space;
        }
        self.space.resize(self.space.len() + count, byte);
    }

    fn text(&mut self, text: &[u8]) {
        let mut rest = text;
        while !rest.is_empty() {
            if self.state == State::Escape {
                let end = memchr::memchr(ESCAPE, rest).unwrap_or(rest.len());
                self.output.extend_from_slice(&rest[..end]);
                if end < rest.len() {
                    self.state = State::Space;
                }
                rest = rest.get(end + 1..).unwrap_or_default();
                continue;
            }
            match rest[0] {
                byte @ (b' ' | b'\t') => {
                    self.pad(byte, 1);
                    rest = &rest[1..];
                }
                ESCAPE => {
                    self.output.append(&mut self.space);
                    self.state = State::Escape;
                    rest = &rest[1..];
                }
                _ => {
                    self.output.append(&mut self.space);
                    self.state = State::Text;
                    let end = memchr::memchr3(b' ', b'\t', ESCAPE, rest).unwrap_or(rest.len());
                    self.output.extend_from_slice(&rest[..end]);
                    rest = &rest[end..];
                }
            }
        }
    }
}

struct Aligner {
    trimmer: Trimmer,
    buffer: Vec<u8>,
    cell: Cell,
    cells: Vec<Cell>,
    lines: Vec<usize>,
    widths: Vec<usize>,
}

fn char_count(bytes: &[u8]) -> usize {
    bytes.iter().filter(|byte| (**byte & 0xC0) != 0x80).count()
}

impl Aligner {
    fn append(&mut self, text: &[u8]) {
        self.buffer.extend_from_slice(text);
        self.cell.size += text.len();
        self.cell.width += char_count(text);
    }

    fn end_cell(&mut self, hard: bool) {
        self.cell.hard = hard;
        self.cells.push(mem::take(&mut self.cell));
    }

    fn line(&self, index: usize) -> &[Cell] {
        let end = self
            .lines
            .get(index + 1)
            .copied()
            .unwrap_or(self.cells.len());
        &self.cells[self.lines[index]..end]
    }

    fn write_padding(&mut self, text: usize, width: usize, tabs: bool) {
        if tabs {
            let width = width.div_ceil(TAB_WIDTH) * TAB_WIDTH;
            self.trimmer
                .pad(b'\t', width.saturating_sub(text).div_ceil(TAB_WIDTH));
        } else {
            self.trimmer.pad(b' ', width.saturating_sub(text));
        }
    }

    fn write_lines(&mut self, start: usize, from: usize, to: usize) -> usize {
        let mut pos = start;
        for index in from..to {
            let mut tabs = true;
            let first = self.lines[index];
            for column in 0..self.line(index).len() {
                let cell = self.cells[first + column];
                if cell.size > 0 {
                    tabs = false;
                    self.trimmer.text(&self.buffer[pos..pos + cell.size]);
                    pos += cell.size;
                }
                if let Some(width) = self.widths.get(column) {
                    self.write_padding(cell.width, *width, tabs);
                }
            }
            if index + 1 == self.lines.len() {
                self.trimmer.text(&self.buffer[pos..pos + self.cell.size]);
                pos += self.cell.size;
            } else {
                self.trimmer.newline();
            }
        }
        pos
    }

    fn format(&mut self, start: usize, from: usize, to: usize) -> usize {
        let mut pos = start;
        let mut from = from;
        let column = self.widths.len();
        let mut current = from;
        while current < to {
            if column + 1 >= self.line(current).len() {
                current += 1;
                continue;
            }
            pos = self.write_lines(pos, from, current);
            from = current;
            let mut width = 0;
            let mut discardable = true;
            while current < to {
                let line = self.line(current);
                if column + 1 >= line.len() {
                    break;
                }
                let cell = line[column];
                width = width.max(cell.width + PADDING);
                discardable &= cell.width == 0 && !cell.hard;
                current += 1;
            }
            self.widths.push(if discardable { 0 } else { width });
            pos = self.format(pos, from, current);
            let _ = self.widths.pop();
            from = current;
            current += 1;
        }
        self.write_lines(pos, from, to)
    }

    fn flush(&mut self) {
        if self.cell.size > 0 {
            self.end_cell(false);
        }
        let _ = self.format(0, 0, self.lines.len());
        self.buffer.clear();
        self.cell = Cell::default();
        self.cells.clear();
        self.lines.clear();
        self.lines.push(0);
    }

    fn write(&mut self, input: &[u8]) {
        let mut start = 0;
        let mut index = 0;
        while let Some(byte) = input.get(index) {
            match *byte {
                ESCAPE => {
                    self.append(&input[start..index]);
                    let inner = &input[index + 1..];
                    let length = memchr::memchr(ESCAPE, inner).unwrap_or(inner.len());
                    let end = (index + length + 2).min(input.len());
                    self.buffer.extend_from_slice(&input[index..end]);
                    self.cell.size += end - index;
                    self.cell.width += char_count(&inner[..length]);
                    start = end;
                    index = end;
                    continue;
                }
                b'\t' | b'\x0B' => {
                    self.append(&input[start..index]);
                    self.end_cell(*byte == b'\t');
                    start = index + 1;
                }
                b'\n' | b'\x0C' => {
                    self.append(&input[start..index]);
                    self.end_cell(false);
                    start = index + 1;
                    let single = self.line(self.lines.len() - 1).len() == 1;
                    self.lines.push(self.cells.len());
                    if *byte == b'\x0C' || single {
                        self.flush();
                    }
                }
                _ => {}
            }
            index += 1;
        }
        self.append(&input[start..]);
    }
}

pub(crate) fn align(input: &[u8]) -> String {
    let mut aligner = Aligner {
        trimmer: Trimmer {
            output: Vec::with_capacity(input.len()),
            space: Vec::new(),
            state: State::Space,
        },
        buffer: Vec::new(),
        cell: Cell::default(),
        cells: Vec::new(),
        lines: vec![0],
        widths: Vec::new(),
    };
    aligner.write(input);
    aligner.flush();
    String::from_utf8(aligner.trimmer.output)
        .unwrap_or_else(|error| String::from_utf8_lossy(error.as_bytes()).into_owned())
}
