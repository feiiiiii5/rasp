mod build;
mod comment;
mod decl;
mod expr;
mod size;
mod stmt;

use std::cell::Cell;
use std::mem;

use crate::ast::{CommentGroup, CommentId, Expr, File, Ident};
use crate::source::{Lines, Pos, Position};
use crate::tabwriter;
use crate::token::Token;

use self::comment::CommentState;
use self::size::Sizes;

const MAX_NEWLINES: i32 = 2;
const INFINITY: i32 = 1 << 30;
const PENDING_CAPACITY: usize = 16;
pub(crate) const ESCAPE: u8 = 0xFF;

const NO_EXTRA_BLANK: u8 = 1;
const NO_EXTRA_LINEBREAK: u8 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Space {
    Ignore,
    Blank,
    Vtab,
    Newline,
    Formfeed,
    Indent,
    Unindent,
}

impl Space {
    const fn is_break(self) -> bool {
        matches!(self, Self::Newline | Self::Formfeed)
    }
}

#[derive(Clone, Copy, Debug)]
struct OutPosition {
    line: i32,
    column: i32,
}

pub(crate) struct Printer<'a, 's> {
    file: &'a File<'s>,
    lines: &'a Lines,
    line_hint: Cell<usize>,

    output: Vec<u8>,
    indent: i32,
    level: i32,
    mode: u8,
    end_alignment: bool,
    implied_semi: bool,
    last_tok: Token,
    prev_open: Token,
    pending: Vec<Space>,
    go_build: Vec<usize>,
    plus_build: Vec<usize>,

    pos: Position,
    out: OutPosition,
    last: Position,
    line_request: Option<usize>,
    line_slots: Vec<i32>,

    comments: &'a [CommentId],
    use_node_comments: bool,
    upcoming: CommentState<'a, 's>,

    measuring: bool,
    broke_line: bool,
    sizes: Sizes,
}

fn at_most_two(n: i32) -> i32 {
    n.min(MAX_NEWLINES)
}

fn may_combine(previous: Token, next: u8) -> bool {
    match previous {
        Token::Int => next == b'.',
        Token::Add => next == b'+',
        Token::Sub => next == b'-',
        Token::Quo => next == b'*',
        Token::Lss => next == b'-' || next == b'<',
        Token::And => next == b'&' || next == b'^',
        _ => false,
    }
}

pub(crate) fn print_file(file: &File<'_>, lines: &Lines, capacity: usize) -> String {
    let output = Vec::with_capacity(capacity + capacity / 4);
    let mut printer = Printer::new(file, lines, output, Sizes::default());
    printer.comments = &file.order;
    printer.use_node_comments = file.order.is_empty();
    printer.next_comment();
    printer.file();
    printer.finish();
    printer.fix_build_lines();
    tabwriter::align(&printer.output)
}

pub(crate) fn print_expr<'s>(file: &File<'s>, lines: &Lines, expr: &Expr<'s>) -> String {
    let mut printer = Printer::new(file, lines, Vec::new(), Sizes::default());
    printer.expr(expr);
    printer.finish();
    tabwriter::align(&printer.output)
}

impl<'a, 's> Printer<'a, 's> {
    fn new(file: &'a File<'s>, lines: &'a Lines, output: Vec<u8>, sizes: Sizes) -> Self {
        Self {
            file,
            lines,
            line_hint: Cell::new(0),
            output,
            indent: 0,
            level: 0,
            mode: 0,
            end_alignment: false,
            implied_semi: false,
            last_tok: Token::Illegal,
            prev_open: Token::Illegal,
            pending: Vec::with_capacity(PENDING_CAPACITY),
            go_build: Vec::new(),
            plus_build: Vec::new(),
            pos: Position {
                offset: 0,
                line: 1,
                column: 1,
            },
            out: OutPosition { line: 1, column: 1 },
            last: Position::default(),
            line_request: None,
            line_slots: Vec::new(),
            comments: &[],
            use_node_comments: true,
            upcoming: CommentState::exhausted(),
            measuring: false,
            broke_line: false,
            sizes,
        }
    }

    fn finish(&mut self) {
        self.implied_semi = false;
        let end = Position {
            offset: INFINITY,
            line: INFINITY,
            column: 0,
        };
        let _ = self.flush(end, Token::Eof);
    }

    fn line_index(&self, pos: Pos) -> usize {
        let offset = pos.offset() as u32;
        let hint = self.line_hint.get();
        let (start, end) = self.lines.range(hint);
        if start <= offset && offset < end {
            return hint;
        }
        let index = self.lines.index(pos);
        self.line_hint.set(index);
        index
    }

    fn line_for(&self, pos: Pos) -> i32 {
        if self.lines.contains(pos) {
            self.line_index(pos) as i32 + 1
        } else {
            0
        }
    }

    fn position_for(&self, pos: Pos) -> Position {
        if self.lines.contains(pos) {
            self.lines.position_at(pos, self.line_index(pos))
        } else {
            Position::default()
        }
    }

    fn set_pos(&mut self, pos: Pos) {
        if pos.is_valid() {
            self.pos = self.position_for(pos);
        }
    }

    fn open_slot(&mut self) -> usize {
        self.line_slots.push(0);
        self.line_slots.len() - 1
    }

    fn close_slot(&mut self, slot: usize) {
        self.line_slots.truncate(slot);
    }

    const fn record_line(&mut self, slot: usize) {
        self.line_request = Some(slot);
    }

    fn grew_since(&self, slot: usize) -> bool {
        self.out.line > self.line_slots[slot]
    }

    fn write_indent(&mut self) {
        let count = self.indent.max(0);
        self.output
            .resize(self.output.len() + count as usize, b'\t');
        self.pos.offset += count;
        self.pos.column += count;
        self.out.column += count;
    }

    fn write_byte(&mut self, byte: u8, count: i32) {
        let mut byte = byte;
        if self.end_alignment {
            match byte {
                b'\t' | b'\x0B' => byte = b' ',
                b'\n' | b'\x0C' => {
                    byte = b'\x0C';
                    self.end_alignment = false;
                }
                _ => {}
            }
        }
        if self.out.column == 1 {
            self.write_indent();
        }
        self.output.resize(self.output.len() + count as usize, byte);
        self.pos.offset += count;
        if matches!(byte, b'\n' | b'\x0C') {
            self.broke_line = true;
            self.pos.line += count;
            self.out.line += count;
            self.pos.column = 1;
            self.out.column = 1;
            return;
        }
        self.pos.column += count;
        self.out.column += count;
    }

    fn write_string(&mut self, pos: Position, text: &str, literal: bool) {
        if self.out.column == 1 {
            self.write_indent();
        }
        if pos.is_valid() {
            self.pos = pos;
        }
        let bytes = text.as_bytes();
        let size = bytes.len() as i32;
        self.pos.offset += size;
        let last_break = if literal {
            self.output.push(ESCAPE);
            self.output.extend_from_slice(bytes);
            self.output.push(ESCAPE);
            memchr::memrchr2(b'\n', b'\x0C', bytes)
        } else {
            self.output.extend_from_slice(bytes);
            None
        };
        if let Some(index) = last_break {
            let breaks = memchr::memchr2_iter(b'\n', b'\x0C', bytes).count() as i32;
            self.end_alignment = true;
            self.broke_line = true;
            self.pos.line += breaks;
            self.out.line += breaks;
            let column = (bytes.len() - index) as i32;
            self.pos.column = column;
            self.out.column = column;
        } else {
            self.pos.column += size;
            self.out.column += size;
        }
        self.last = self.pos;
    }

    fn write_whitespace(&mut self, count: usize) {
        let mut index = 0;
        while index < count {
            match self.pending[index] {
                Space::Ignore => {}
                Space::Indent => self.indent += 1,
                Space::Unindent => self.indent = (self.indent - 1).max(0),
                space @ (Space::Newline | Space::Formfeed) => {
                    if index + 1 < count && self.pending[index + 1] == Space::Unindent {
                        self.pending[index] = Space::Unindent;
                        self.pending[index + 1] = Space::Formfeed;
                        continue;
                    }
                    let byte = if space == Space::Newline {
                        b'\n'
                    } else {
                        b'\x0C'
                    };
                    self.write_byte(byte, 1);
                }
                Space::Blank => self.write_byte(b' ', 1),
                Space::Vtab => self.write_byte(b'\x0B', 1),
            }
            index += 1;
        }
        let _ = self.pending.drain(..count);
    }

    const fn track_open(&mut self) {
        match self.last_tok {
            Token::Illegal => {}
            Token::LParen | Token::LBrack => self.prev_open = self.last_tok,
            _ => self.prev_open = Token::Illegal,
        }
    }

    const fn toggle(&mut self, mode: u8) {
        self.track_open();
        self.mode ^= mode;
    }

    fn space(&mut self, space: Space) {
        self.track_open();
        if space == Space::Ignore {
            return;
        }
        if self.pending.len() == PENDING_CAPACITY {
            self.write_whitespace(PENDING_CAPACITY);
        }
        self.pending.push(space);
        if space.is_break() {
            self.implied_semi = false;
        }
        self.last_tok = Token::Illegal;
    }

    fn blank(&mut self) {
        self.space(Space::Blank);
    }

    fn word(&mut self, ident: &Ident<'s>) {
        self.track_open();
        self.last_tok = Token::Ident;
        self.emit(ident.name, false, true);
    }

    fn literal(&mut self, kind: Token, text: &str) {
        self.track_open();
        self.last_tok = kind;
        self.emit(text, true, true);
    }

    fn token(&mut self, token: Token) {
        self.track_open();
        let text = token.as_str();
        if may_combine(self.last_tok, text.as_bytes()[0]) {
            self.pending.clear();
            self.pending.push(Space::Blank);
        }
        let implied_semi = matches!(
            token,
            Token::Break
                | Token::Continue
                | Token::Fallthrough
                | Token::Return
                | Token::Inc
                | Token::Dec
                | Token::RParen
                | Token::RBrack
                | Token::RBrace
        );
        self.last_tok = token;
        self.emit(text, false, implied_semi);
    }

    fn token_blank(&mut self, token: Token) {
        self.token(token);
        self.blank();
    }

    fn token_at(&mut self, pos: Pos, token: Token) {
        self.set_pos(pos);
        self.token(token);
    }

    fn emit(&mut self, text: &str, literal: bool, implied_semi: bool) {
        let mut implied_semi = implied_semi;
        let next = self.pos;
        let (wrote_newline, dropped_formfeed) = self.flush(next, self.last_tok);
        if !self.implied_semi {
            let mut count = at_most_two(next.line - self.pos.line);
            if wrote_newline && count == MAX_NEWLINES {
                count = MAX_NEWLINES - 1;
            }
            if count > 0 {
                let byte = if dropped_formfeed { b'\x0C' } else { b'\n' };
                self.write_byte(byte, count);
                implied_semi = false;
            }
        }
        if let Some(slot) = self.line_request.take()
            && let Some(line) = self.line_slots.get_mut(slot)
        {
            *line = self.out.line;
        }
        self.write_string(next, text, literal);
        self.implied_semi = implied_semi;
    }

    fn flush(&mut self, next: Position, token: Token) -> (bool, bool) {
        if self.comment_before(next) {
            return self.intersperse_comments(next, token);
        }
        self.write_whitespace(self.pending.len());
        (false, false)
    }

    fn linebreak(&mut self, line: i32, min: i32, space: Space, new_section: bool) -> i32 {
        let mut count = at_most_two(line - self.pos.line).max(min);
        let mut breaks = 0;
        if count > 0 {
            self.space(space);
            if new_section {
                self.space(Space::Formfeed);
                count -= 1;
                breaks = 2;
            }
            breaks += count;
            for _ in 0..count {
                self.space(Space::Newline);
            }
        }
        breaks
    }

    fn set_comment(&mut self, id: Option<&'a CommentId>) {
        let Some(id) = id else {
            return;
        };
        if !self.use_node_comments {
            return;
        }
        if self.upcoming.index < self.comments.len() {
            let start = self.file.comment(*id).pos();
            let _ = self.flush(self.position_for(start), Token::Illegal);
        }
        self.comments = std::slice::from_ref(id);
        self.upcoming.index = 0;
        if self.upcoming.offset == INFINITY {
            self.next_comment();
        }
    }

    fn group(&self, index: usize) -> Option<&'a CommentGroup<'s>> {
        self.comments.get(index).map(|id| self.file.comment(*id))
    }

    fn without_level(&mut self, print: impl FnOnce(&mut Self)) {
        let level = mem::take(&mut self.level);
        print(self);
        self.level = level;
    }
}
