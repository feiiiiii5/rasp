use std::borrow::Cow;

use oxc_formatter_core::{IndentStyle, LineEnding, spec::format_trimmed_number, string_width};

use crate::options::{JsonFormatOptions, JsonVariant, ObjectWrap};

const STRING: u32 = 1 << 0;
const NUMBER: u32 = 1 << 1;
const OPEN: u32 = 1 << 2;
const CLOSE: u32 = 1 << 3;
const KEY: u32 = 1 << 4;
const OBJECT: u32 = 1 << 5;
const NON_ASCII: u32 = 1 << 6;
const REWRITE: u32 = 1 << 7;
const FORCED: u32 = 1 << 8;
const FILL: u32 = 1 << 9;
const BLANK_BEFORE: u32 = 1 << 10;
const ALL_ARRAYS: u32 = 1 << 11;
const ALL_OBJECTS: u32 = 1 << 12;
const HAS_BLANK: u32 = 1 << 13;

const LOW: u64 = 0x0101_0101_0101_0101;
const HIGH: u64 = 0x8080_8080_8080_8080;

#[derive(Clone, Copy)]
struct Token {
    start: u32,
    end: u32,
    flags: u32,
}

struct Container {
    token: usize,
    flat_start: u64,
    entries: usize,
    flags: u32,
}

struct Scanner<'s> {
    source: &'s str,
    bytes: &'s [u8],
    at: usize,
    flat_width: u64,
    tokens: Vec<Token>,
    open: Vec<Container>,
    trims_numbers: bool,
    always_expands: bool,
    keeps_expanded_objects: bool,
    padding: u64,
}

pub fn format_strict(source: &str, options: &JsonFormatOptions) -> Option<String> {
    if options.variant == JsonVariant::Json5 || source.len() >= u32::MAX as usize / 2 {
        return None;
    }
    let always_expands = options.variant == JsonVariant::JsonStringify;
    let mut scanner = Scanner {
        source,
        bytes: source.as_bytes(),
        at: 0,
        flat_width: 0,
        tokens: Vec::with_capacity(source.len() / 8),
        open: Vec::new(),
        trims_numbers: !always_expands,
        always_expands,
        keeps_expanded_objects: options.object_wrap == ObjectWrap::Preserve,
        padding: if options.bracket_spacing.value() { 2 } else { 0 },
    };
    scanner.scan()?;
    Some(Writer::new(source, options, &scanner.tokens).write())
}

impl Scanner<'_> {
    fn scan(&mut self) -> Option<()> {
        self.skip_whitespace();
        self.value(0)?;
        while let Some(container) = self.open.last() {
            let is_object = container.flags & OBJECT != 0;
            let is_first = container.entries == 0;
            let newlines = self.skip_whitespace();
            let closes = self.byte() == Some(if is_object { b'}' } else { b']' });
            if closes {
                self.close();
                continue;
            }
            let mut flags = 0;
            if is_first {
                if is_object && self.keeps_expanded_objects && newlines > 0 {
                    self.flag(FORCED);
                }
            } else {
                if self.byte() != Some(b',') {
                    return None;
                }
                self.at += 1;
                self.flat_width += 2;
                let after_comma = self.skip_whitespace() >= 2;
                let has_blank = if is_object {
                    newlines >= 2 || (newlines == 0 && after_comma)
                } else {
                    after_comma
                };
                if has_blank && !self.always_expands {
                    flags = BLANK_BEFORE;
                    self.flag(if is_object { FORCED } else { HAS_BLANK });
                }
            }
            if is_object {
                self.string(flags | KEY)?;
                self.skip_whitespace();
                if self.byte() != Some(b':') {
                    return None;
                }
                self.at += 1;
                self.flat_width += 2;
                self.skip_whitespace();
                flags = 0;
            }
            if let Some(container) = self.open.last_mut() {
                container.entries += 1;
            }
            self.value(flags)?;
        }
        self.skip_whitespace();
        (self.at == self.bytes.len()).then_some(())
    }

    fn byte(&self) -> Option<u8> {
        self.bytes.get(self.at).copied()
    }

    fn word(&self) -> Option<u64> {
        let (word, _) = self.bytes.get(self.at..)?.split_first_chunk::<8>()?;
        Some(u64::from_le_bytes(*word))
    }

    fn flag(&mut self, flag: u32) {
        if let Some(container) = self.open.last_mut() {
            container.flags |= flag;
        }
    }

    fn unflag(&mut self, flags: u32) {
        if let Some(container) = self.open.last_mut() {
            container.flags &= !flags;
        }
    }

    fn skip_whitespace(&mut self) -> usize {
        let mut newlines = 0;
        while let Some(byte) = self.byte() {
            match byte {
                b' ' => {
                    self.at += 1;
                    while let Some(word) = self.word() {
                        let same = (word ^ (LOW * 0x20)).trailing_zeros() as usize / 8;
                        self.at += same;
                        if same < 8 {
                            break;
                        }
                    }
                }
                b'\t' => self.at += 1,
                b'\n' => {
                    self.at += 1;
                    newlines += 1;
                }
                b'\r' => {
                    self.at += 1;
                    if self.byte() == Some(b'\n') {
                        self.at += 1;
                    }
                    newlines += 1;
                }
                _ => break,
            }
        }
        newlines
    }

    fn value(&mut self, flags: u32) -> Option<()> {
        match self.byte()? {
            b'"' => {
                self.unflag(FILL | ALL_ARRAYS | ALL_OBJECTS);
                self.string(flags)
            }
            b'-' | b'0'..=b'9' => {
                self.unflag(ALL_ARRAYS | ALL_OBJECTS);
                self.number(flags)
            }
            b'{' => {
                self.unflag(FILL | ALL_ARRAYS);
                self.open(flags | OBJECT);
                Some(())
            }
            b'[' => {
                self.unflag(FILL | ALL_OBJECTS);
                self.open(flags);
                Some(())
            }
            b't' => self.word_literal("true", flags),
            b'f' => self.word_literal("false", flags),
            b'n' => self.word_literal("null", flags),
            _ => None,
        }
    }

    fn open(&mut self, flags: u32) {
        self.open.push(Container {
            token: self.tokens.len(),
            flat_start: self.flat_width,
            entries: 0,
            flags: flags | OPEN | FILL | ALL_ARRAYS | ALL_OBJECTS,
        });
        self.tokens.push(Token { start: 0, end: 0, flags: 0 });
        self.at += 1;
        self.flat_width += 1;
    }

    fn close(&mut self) {
        let Some(mut container) = self.open.pop() else { return };
        self.at += 1;
        self.flat_width += 1;
        let is_object = container.flags & OBJECT != 0;
        if container.entries > 0 {
            if is_object {
                self.flat_width += self.padding;
            } else if container.entries > 1 && container.flags & (ALL_ARRAYS | ALL_OBJECTS) != 0 {
                container.flags |= FORCED;
            }
            if self.always_expands {
                container.flags |= FORCED;
            }
            if is_object || self.always_expands {
                container.flags &= !FILL;
            } else if container.flags & FILL != 0 && container.flags & HAS_BLANK != 0 {
                container.flags |= FORCED;
            }
        } else {
            container.flags &= !FILL;
        }
        if let Some(parent) = self.open.last_mut() {
            parent.flags |= container.flags & FORCED;
            if container.entries < 2 {
                parent.flags &= !(ALL_ARRAYS | ALL_OBJECTS);
            }
        }
        let width = self.flat_width - container.flat_start;
        if let Some(token) = self.tokens.get_mut(container.token) {
            token.start = u32::try_from(width).unwrap_or(u32::MAX);
            token.flags = container.flags;
        }
        let end = index(self.tokens.len());
        if let Some(token) = self.tokens.get_mut(container.token) {
            token.end = end;
        }
        let entries = u32::from(container.entries != 0);
        self.tokens.push(Token {
            start: entries,
            end: 0,
            flags: CLOSE | (container.flags & OBJECT),
        });
    }

    fn word_literal(&mut self, word: &str, flags: u32) -> Option<()> {
        self.unflag(FILL | ALL_ARRAYS | ALL_OBJECTS);
        let start = self.at;
        if !self.bytes.get(start..)?.starts_with(word.as_bytes()) {
            return None;
        }
        self.at += word.len();
        self.flat_width += word.len() as u64;
        self.push(start, flags);
        Some(())
    }

    fn push(&mut self, start: usize, flags: u32) {
        self.tokens.push(Token { start: index(start), end: index(self.at), flags });
    }

    fn string(&mut self, mut flags: u32) -> Option<()> {
        let start = self.at;
        if self.byte() != Some(b'"') {
            return None;
        }
        self.at += 1;
        loop {
            while let Some(word) = self.word() {
                let special = special_bytes(word);
                if special == 0 {
                    self.at += 8;
                    continue;
                }
                self.at += special.trailing_zeros() as usize / 8;
                break;
            }
            match self.byte()? {
                b'"' => break,
                b'\\' => {
                    self.at += match self.bytes.get(self.at + 1)? {
                        b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't' => 2,
                        b'u' if self
                            .bytes
                            .get(self.at + 2..self.at + 6)?
                            .iter()
                            .all(u8::is_ascii_hexdigit) =>
                        {
                            6
                        }
                        _ => return None,
                    };
                }
                0..0x20 | 0x7F => return None,
                0x80.. => {
                    flags |= NON_ASCII;
                    while self.byte().is_some_and(|byte| byte >= 0x80) {
                        self.at += 1;
                    }
                }
                _ => self.at += 1,
            }
        }
        self.at += 1;
        let already_expands =
            self.open.last().is_some_and(|container| container.flags & FORCED != 0);
        self.flat_width += if flags & NON_ASCII == 0 || already_expands {
            (self.at - start) as u64
        } else {
            string_width(self.source.get(start..self.at)?) as u64
        };
        self.push(start, flags | STRING);
        Some(())
    }

    fn digits(&mut self) -> Option<()> {
        let start = self.at;
        while self.byte().is_some_and(|byte| byte.is_ascii_digit()) {
            self.at += 1;
        }
        (self.at > start).then_some(())
    }

    fn number(&mut self, mut flags: u32) -> Option<()> {
        let start = self.at;
        if self.byte() == Some(b'-') {
            self.at += 1;
        }
        if self.byte() == Some(b'0') {
            self.at += 1;
        } else {
            self.digits()?;
        }
        let integer_end = self.at;
        if self.byte() == Some(b'.') {
            self.at += 1;
            self.digits()?;
        }
        if matches!(self.byte(), Some(b'e' | b'E')) {
            self.at += 1;
            if matches!(self.byte(), Some(b'+' | b'-')) {
                self.at += 1;
            }
            self.digits()?;
        }
        if !matches!(self.byte(), None | Some(b' ' | b'\t' | b'\n' | b'\r' | b',' | b']' | b'}')) {
            return None;
        }
        let mut width = self.at - start;
        if self.trims_numbers && self.at > integer_end {
            let trimmed = trimmed(self.source.get(start..self.at)?);
            if let Cow::Owned(trimmed) = trimmed {
                width = trimmed.len();
                flags |= REWRITE;
            }
        }
        self.flat_width += width as u64;
        self.push(start, flags | NUMBER);
        Some(())
    }
}

fn index(at: usize) -> u32 {
    u32::try_from(at).unwrap_or(u32::MAX)
}

fn trimmed(number: &str) -> Cow<'_, str> {
    format_trimmed_number(number, true)
}

fn special_bytes(word: u64) -> u64 {
    let equals = |byte: u8| {
        let differs = word ^ (LOW * u64::from(byte));
        differs.wrapping_sub(LOW) & !differs
    };
    let controls = word.wrapping_sub(LOW * 0x20) & !word;
    (equals(b'"') | equals(b'\\') | equals(0x7F) | controls | word) & HIGH
}

struct Frame {
    is_object: bool,
    is_expanded: bool,
    fills: bool,
}

struct Writer<'s> {
    source: &'s str,
    tokens: &'s [Token],
    out: String,
    newline: &'static str,
    indent: &'static str,
    indent_repeat: usize,
    indent_width: usize,
    line_width: usize,
    column: usize,
    padding: bool,
    trailing_comma: bool,
}

const SPACES: &str = "                                                                ";
const TABS: &str = "\t\t\t\t\t\t\t\t\t\t\t\t\t\t\t\t\t\t\t\t\t\t\t\t\t\t\t\t\t\t\t\t";

impl<'s> Writer<'s> {
    fn new(source: &'s str, options: &JsonFormatOptions, tokens: &'s [Token]) -> Self {
        let indent_width = usize::from(options.indent_width.value());
        let (indent, indent_repeat) = match options.indent_style {
            IndentStyle::Tab => (TABS, 1),
            IndentStyle::Space => (SPACES, indent_width),
        };
        Self {
            source,
            tokens,
            out: String::with_capacity(source.len() + source.len() / 8 + 16),
            newline: match options.line_ending {
                LineEnding::Lf => "\n",
                LineEnding::Crlf => "\r\n",
                LineEnding::Cr => "\r",
            },
            indent,
            indent_repeat,
            indent_width,
            line_width: usize::from(options.line_width.value()),
            column: 0,
            padding: options.bracket_spacing.value(),
            trailing_comma: options.allow_trailing_comma(),
        }
    }

    fn break_line(&mut self, depth: usize) {
        self.out.push_str(self.newline);
        let mut left = depth * self.indent_repeat;
        while left > 0 {
            let take = left.min(self.indent.len());
            self.out.push_str(self.indent.get(..take).unwrap_or_default());
            left -= take;
        }
        self.column = depth * self.indent_width;
    }

    fn write(mut self) -> String {
        let mut frames: Vec<Frame> = Vec::new();
        let mut is_first = true;
        let mut follows_key = false;
        for at in 0..self.tokens.len() {
            let Some(&token) = self.tokens.get(at) else { break };
            if token.flags & CLOSE != 0 {
                let Some(frame) = frames.pop() else { break };
                if token.start != 0 {
                    if frame.is_expanded {
                        if self.trailing_comma {
                            self.out.push(',');
                        }
                        self.break_line(frames.len());
                    } else if frame.is_object && self.padding {
                        self.out.push(' ');
                    }
                }
                self.out.push(if frame.is_object { '}' } else { ']' });
                is_first = false;
                continue;
            }
            if follows_key {
                follows_key = false;
            } else if let Some(frame) = frames.last() {
                self.separate(token, frame, is_first, frames.len(), at);
            }
            if token.flags & OPEN != 0 {
                let is_object = token.flags & OBJECT != 0;
                let is_expanded = frames.last().is_none_or(|parent| parent.is_expanded)
                    && !self.fits_flat(token, frames.len());
                self.out.push(if is_object { '{' } else { '[' });
                frames.push(Frame { is_object, is_expanded, fills: token.flags & FILL != 0 });
                is_first = true;
                continue;
            }
            is_first = false;
            if token.flags & KEY != 0 {
                if self.tokens.get(at + 1).is_some_and(|next| next.flags & OPEN != 0) {
                    self.column += self.width(token) + 2;
                }
                self.out.push_str(self.text(token));
                self.out.push_str(": ");
                follows_key = true;
            } else if token.flags & REWRITE != 0 {
                self.out.push_str(&trimmed(self.text(token)));
            } else {
                self.out.push_str(self.text(token));
            }
        }
        self.out.push_str(self.newline);
        self.out
    }

    fn separate(&mut self, token: Token, frame: &Frame, is_first: bool, depth: usize, at: usize) {
        if !is_first {
            self.out.push(',');
            self.column += 1;
        }
        if !frame.is_expanded {
            if !is_first || (frame.is_object && self.padding) {
                self.out.push(' ');
            }
            return;
        }
        if token.flags & BLANK_BEFORE != 0 {
            self.out.push_str(self.newline);
        } else if frame.fills && !is_first {
            let is_last = self.tokens.get(at + 1).is_none_or(|next| next.flags & CLOSE != 0);
            let comma = usize::from(!is_last || self.trailing_comma);
            if self.column + 1 + self.width(token) + comma <= self.line_width {
                self.out.push(' ');
                self.column += 1 + self.width(token);
                return;
            }
        }
        self.break_line(depth);
        if frame.fills {
            self.column += self.width(token);
        }
    }

    fn fits_flat(&self, token: Token, depth: usize) -> bool {
        if token.flags & FORCED != 0 {
            return false;
        }
        let after = self.tokens.get(token.end as usize + 1);
        let is_last = after.is_none_or(|next| next.flags & CLOSE != 0);
        let comma = usize::from(depth > 0 && (!is_last || self.trailing_comma));
        self.column + token.start as usize + comma <= self.line_width
    }

    fn text(&self, token: Token) -> &'s str {
        self.source.get(token.start as usize..token.end as usize).unwrap_or_default()
    }

    fn width(&self, token: Token) -> usize {
        if token.flags & REWRITE != 0 {
            trimmed(self.text(token)).len()
        } else if token.flags & NON_ASCII != 0 {
            string_width(self.text(token))
        } else {
            (token.end - token.start) as usize
        }
    }
}
