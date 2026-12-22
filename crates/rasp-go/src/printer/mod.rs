mod build;
mod comment;
mod decl;
mod expr;
mod layout;
mod size;
mod stmt;
#[cfg(test)]
mod tabwriter;

use std::cell::Cell;
use std::mem;

use crate::ast::{CommentGroup, CommentId, Comments, Expr, Ident};
use crate::source::{Lines, Pos, Position};
use crate::token::Token;

use self::build::BuildLines;
use self::comment::CommentState;
use self::layout::Layout;
pub(crate) use self::layout::Mode;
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
    groups: &'a Comments<'s>,
    lines: &'a Lines,
    line_hint: Cell<usize>,
    previous_decl: Token,

    layout: Layout,
    indent: i32,
    level: i32,
    mode: u8,
    end_alignment: bool,
    implied_semi: bool,
    last_tok: Token,
    prev_open: Token,
    pending: Pending,
    build: BuildLines,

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
    longest: usize,
    sizes: Sizes,
}

#[derive(Clone, Copy)]
struct Pending {
    spaces: [Space; PENDING_CAPACITY],
    len: usize,
}

impl Pending {
    const EMPTY: Self = Self {
        spaces: [Space::Ignore; PENDING_CAPACITY],
        len: 0,
    };

    fn as_slice(&self) -> &[Space] {
        &self.spaces[..self.len]
    }

    fn as_mut_slice(&mut self) -> &mut [Space] {
        &mut self.spaces[..self.len]
    }

    const fn push(&mut self, space: Space) {
        self.spaces[self.len] = space;
        self.len += 1;
    }

    fn remove_first(&mut self, count: usize) {
        if count == self.len {
            self.len = 0;
            return;
        }
        self.spaces.copy_within(count..self.len, 0);
        self.len -= count;
    }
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

fn into_string(output: Vec<u8>) -> String {
    String::from_utf8(output)
        .unwrap_or_else(|error| String::from_utf8_lossy(error.as_bytes()).into_owned())
}

pub(crate) enum Printed {
    Text(String),
    NeedsMarks,
}

pub(crate) fn print_expr<'s>(comments: &Comments<'s>, lines: &Lines, expr: &Expr<'s>) -> String {
    let layout = Layout::new(Mode::Aligned, 0);
    let mut printer = Printer::new(comments, lines, layout, Sizes::default());
    printer.expr(expr);
    printer.finish();
    into_string(printer.layout.finish())
}

impl Printer<'static, 'static> {
    pub(crate) fn for_file(mode: Mode, capacity: usize) -> Self {
        let layout = Layout::new(mode, capacity + capacity / 16);
        let mut printer = Self::new(Comments::NONE, Lines::NONE, layout, Sizes::default());
        printer.use_node_comments = false;
        printer
    }

    pub(crate) fn output(self) -> Printed {
        let build = self.build;
        let is_marked = self.layout.is_marked();
        let output = self.layout.finish();
        if is_marked {
            let marked = build.fix(output, &[ESCAPE]);
            Printed::Text(into_string(Layout::replay(&marked).finish()))
        } else if build.is_empty() {
            Printed::Text(into_string(output))
        } else if build.is_even() {
            Printed::Text(into_string(build.fix(output, &[])))
        } else {
            Printed::NeedsMarks
        }
    }
}

impl<'a, 's> Printer<'a, 's> {
    fn new(comments: &'a Comments<'s>, lines: &'a Lines, layout: Layout, sizes: Sizes) -> Self {
        Self {
            groups: comments,
            lines,
            line_hint: Cell::new(0),
            previous_decl: Token::Illegal,
            layout,
            indent: 0,
            level: 0,
            mode: 0,
            end_alignment: false,
            implied_semi: false,
            last_tok: Token::Illegal,
            prev_open: Token::Illegal,
            pending: Pending::EMPTY,
            build: BuildLines::default(),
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
            longest: usize::MAX,
            sizes,
        }
    }

    pub(crate) fn attached<'b, 'n>(
        self,
        comments: &'b Comments<'n>,
        lines: &'b Lines,
    ) -> Printer<'b, 'n> {
        let mut printer = Printer {
            groups: comments,
            lines,
            line_hint: self.line_hint,
            previous_decl: self.previous_decl,
            layout: self.layout,
            indent: self.indent,
            level: self.level,
            mode: self.mode,
            end_alignment: self.end_alignment,
            implied_semi: self.implied_semi,
            last_tok: self.last_tok,
            prev_open: self.prev_open,
            pending: self.pending,
            build: self.build,
            pos: self.pos,
            out: self.out,
            last: self.last,
            line_request: self.line_request,
            line_slots: self.line_slots,
            comments: &comments.order,
            use_node_comments: self.use_node_comments,
            upcoming: self.upcoming.detached(),
            measuring: self.measuring,
            broke_line: self.broke_line,
            longest: self.longest,
            sizes: self.sizes.emptied(),
        };
        printer.find_upcoming_comment();
        printer
    }

    pub(crate) fn detached(self) -> Printer<'static, 'static> {
        let mut upcoming = self.upcoming;
        let offset = mem::replace(&mut upcoming.offset, INFINITY);
        let mut printer = Printer { upcoming, ..self }.attached(Comments::NONE, Lines::NONE);
        printer.upcoming.offset = offset;
        printer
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
        if let Some(index) = self.lines.known_index(pos) {
            return index;
        }
        let index = self.lines.index_near(pos, self.line_hint.get());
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
        self.layout.indent(count as usize);
        self.moved(count);
    }

    const fn moved(&mut self, count: i32) {
        self.pos.offset += count;
        self.pos.column += count;
        self.out.column += count;
    }

    fn write_blank(&mut self) {
        if self.out.column == 1 {
            self.write_indent();
        }
        self.layout.blank();
        self.moved(1);
    }

    fn write_separator(&mut self, hard: bool) {
        if self.end_alignment {
            self.write_blank();
            return;
        }
        if self.out.column == 1 {
            self.write_indent();
        }
        self.layout.end_cell(hard);
        self.moved(1);
    }

    fn write_newlines(&mut self, ends_section: bool, count: i32) {
        let ends_section = mem::take(&mut self.end_alignment) || ends_section;
        if self.out.column == 1 {
            let count = self.indent.max(0);
            self.layout.indent_blank_line(count as usize);
            self.pos.offset += count;
        }
        for _ in 0..count {
            self.layout.newline(ends_section);
        }
        self.broke_line = true;
        self.pos.offset += count;
        self.pos.line += count;
        self.out.line += count;
        self.pos.column = 1;
        self.out.column = 1;
    }

    fn start_text(&mut self, pos: Position) {
        if self.out.column == 1 {
            self.write_indent();
        }
        if pos.is_valid() {
            self.pos = pos;
        }
    }

    fn end_text(&mut self, size: usize) {
        let size = size as i32;
        let pos = Position {
            offset: self.pos.offset + size,
            line: self.pos.line,
            column: self.pos.column + size,
        };
        self.out.column += size;
        self.pos = pos;
        self.last = pos;
    }

    fn write_literal(&mut self, pos: Position, text: &str) {
        self.start_text(pos);
        self.layout.escaped(text.as_bytes());
        if self.may_span_lines(text)
            && let Some(index) = memchr::memrchr2(b'\n', b'\x0C', text.as_bytes())
        {
            self.end_long_text(text, index);
        } else {
            self.end_text(text.len());
        }
    }

    fn may_span_lines(&self, text: &str) -> bool {
        text.starts_with('`') || self.lines.has_formfeeds()
    }

    fn end_long_text(&mut self, text: &str, last_break: usize) {
        let breaks = memchr::memchr2_iter(b'\n', b'\x0C', text.as_bytes()).count() as i32;
        self.end_alignment = true;
        self.broke_line = true;
        self.pos.offset += text.len() as i32;
        self.pos.line += breaks;
        self.out.line += breaks;
        let column = (text.len() - last_break) as i32;
        self.pos.column = column;
        self.out.column = column;
        self.last = self.pos;
    }

    fn write_whitespace(&mut self, count: usize) {
        let mut index = 0;
        while index < count {
            match self.pending.spaces[index] {
                Space::Ignore => {}
                Space::Indent => self.indent += 1,
                Space::Unindent => self.indent = (self.indent - 1).max(0),
                space @ (Space::Newline | Space::Formfeed) => {
                    if index + 1 < count && self.pending.spaces[index + 1] == Space::Unindent {
                        self.pending.spaces[index] = Space::Unindent;
                        self.pending.spaces[index + 1] = Space::Formfeed;
                        continue;
                    }
                    self.write_newlines(space == Space::Formfeed, 1);
                }
                Space::Blank => self.write_blank(),
                Space::Vtab => self.write_separator(false),
            }
            index += 1;
        }
        self.pending.remove_first(count);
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
        if self.pending.len == PENDING_CAPACITY {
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
        self.emit(true);
        self.layout.text(ident.name.as_bytes());
        self.end_text(ident.name.len());
    }

    fn literal(&mut self, kind: Token, text: &str) {
        self.track_open();
        self.last_tok = kind;
        self.emit(true);
        self.write_literal(self.pos, text);
    }

    fn token(&mut self, token: Token) {
        self.track_open();
        let text = token.as_str();
        if may_combine(self.last_tok, text.as_bytes()[0]) {
            self.pending.len = 0;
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
        self.emit(implied_semi);
        self.layout.short_text(token.padded_str(), text.len());
        self.end_text(text.len());
    }

    fn token_blank(&mut self, token: Token) {
        self.token(token);
        self.blank();
    }

    fn token_at(&mut self, pos: Pos, token: Token) {
        self.set_pos(pos);
        self.token(token);
    }

    fn emit(&mut self, implied_semi: bool) {
        let mut implied_semi = implied_semi;
        let next = self.pos;
        if self.comment_before(next) {
            let (wrote_newline, dropped_formfeed) = self.intersperse_comments(next, self.last_tok);
            if !self.implied_semi {
                let mut count = at_most_two(next.line - self.pos.line);
                if wrote_newline && count == MAX_NEWLINES {
                    count = MAX_NEWLINES - 1;
                }
                if count > 0 {
                    self.write_newlines(dropped_formfeed, count);
                    implied_semi = false;
                }
            }
        } else if self.pending.len == 1 && self.pending.spaces[0] == Space::Blank {
            self.pending.len = 0;
            self.write_blank();
        } else if self.pending.len > 0 {
            self.write_whitespace(self.pending.len);
        }
        if let Some(slot) = self.line_request.take()
            && let Some(line) = self.line_slots.get_mut(slot)
        {
            *line = self.out.line;
        }
        self.start_text(next);
        self.implied_semi = implied_semi;
    }

    fn flush(&mut self, next: Position, token: Token) -> (bool, bool) {
        if self.comment_before(next) {
            return self.intersperse_comments(next, token);
        }
        self.write_whitespace(self.pending.len);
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
            let start = self.groups.get(*id).pos();
            let _ = self.flush(self.position_for(start), Token::Illegal);
        }
        self.comments = std::slice::from_ref(id);
        self.upcoming.index = 0;
        if self.upcoming.offset == INFINITY {
            self.next_comment();
        }
    }

    fn group(&self, index: usize) -> Option<&'a CommentGroup<'s>> {
        self.comments.get(index).map(|id| self.groups.get(*id))
    }

    fn without_level(&mut self, print: impl FnOnce(&mut Self)) {
        let level = mem::take(&mut self.level);
        print(self);
        self.level = level;
    }
}
