use std::borrow::Cow;
use std::mem;

use crate::source::{Lines, MergedLines, Pos};
use crate::swar;
use crate::token::Token;
use crate::unicode::{is_digit, is_letter};

const BOM: char = '\u{FEFF}';

const MAX_DIRECTIVE_NUMBER: u64 = 1 << 30;

#[derive(Debug)]
pub(crate) struct ScanError {
    pub(crate) offset: usize,
    pub(crate) message: String,
}

type Scan<T> = Result<T, Box<ScanError>>;

const IDENT_BYTE: [bool; 256] = {
    let mut table = [false; 256];
    let mut byte = 0;
    while byte < 256 {
        table[byte] = (byte as u8).is_ascii_alphanumeric() || byte as u8 == b'_';
        byte += 1;
    }
    table
};

const PLAIN_STRING_BYTE: [bool; 256] = {
    let mut table = [true; 256];
    table[b'"' as usize] = false;
    table[b'\\' as usize] = false;
    table[b'\n' as usize] = false;
    table
};

const SHORT_STRING: usize = 24;

#[derive(Debug)]
pub(crate) struct Scanner<'s> {
    src: &'s str,
    bytes: &'s [u8],
    offset: usize,
    start: usize,
    line: u32,
    lines: Lines,
    insert_semicolon: bool,
    pending_newline: Option<usize>,
    automatic_semicolon: bool,
    has_carriage_returns: bool,
}

#[cold]
fn error<T>(offset: usize, message: impl Into<String>) -> Scan<T> {
    Err(Box::new(ScanError {
        offset,
        message: message.into(),
    }))
}

const fn literal_name(prefix: u8) -> &'static str {
    match prefix {
        b'x' => "hexadecimal literal",
        b'o' | b'0' => "octal literal",
        b'b' => "binary literal",
        _ => "decimal literal",
    }
}

fn code_point(c: Option<char>) -> String {
    c.map_or_else(String::new, |c| {
        let shown = if c.is_control() {
            String::new()
        } else {
            format!(" '{c}'")
        };
        format!("U+{:04X}{shown}", u32::from(c))
    })
}

fn invalid_separator(literal: &[u8]) -> Option<usize> {
    let mut prefix = b' ';
    let mut kind = b'.';
    let mut index = 0;
    if literal.len() >= 2 && literal[0] == b'0' {
        prefix = literal[1].to_ascii_lowercase();
        if matches!(prefix, b'x' | b'o' | b'b') {
            kind = b'0';
            index = 2;
        }
    }
    while index < literal.len() {
        let previous = kind;
        let byte = literal[index];
        if byte == b'_' {
            if previous != b'0' {
                return Some(index);
            }
            kind = b'_';
        } else if byte.is_ascii_digit() || prefix == b'x' && byte.is_ascii_hexdigit() {
            kind = b'0';
        } else {
            if previous == b'_' {
                return Some(index - 1);
            }
            kind = b'.';
        }
        index += 1;
    }
    (kind == b'_').then(|| literal.len() - 1)
}

fn strip_carriage_returns(text: &str, block_comment: bool) -> Cow<'_, str> {
    if memchr::memchr(b'\r', text.as_bytes()).is_none() {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        let closes = block_comment && out.len() > 2 && out.ends_with('*');
        if c != '\r' || closes && chars.peek() == Some(&'/') {
            out.push(c);
        }
    }
    Cow::Owned(out)
}

fn trailing_number(text: &str) -> Option<(usize, Option<u64>)> {
    let start = text.rfind(':')? + 1;
    let digits = &text[start..];
    let number = digits
        .bytes()
        .all(|byte| byte.is_ascii_digit())
        .then(|| digits.parse().ok())
        .flatten();
    Some((start, number))
}

fn check_line_directive(start: usize, text: &str) -> Scan<()> {
    let Some(directive) = text[2..].strip_prefix("line ") else {
        return Ok(());
    };
    let start = start + 2 + "line ".len();
    let valid = |number: u64| (1..=MAX_DIRECTIVE_NUMBER).contains(&number);
    let invalid = |kind, at: usize, text: &str| {
        error(
            start + at,
            format!("invalid {kind} number: {}", &text[at..]),
        )
    };
    let Some((last, number)) = trailing_number(directive) else {
        return Ok(());
    };
    let Some(number) = number else {
        return invalid("line", last, directive);
    };
    match trailing_number(&directive[..last - 1]) {
        Some((_, Some(_))) if !valid(number) => invalid("column", last, directive),
        Some((line, Some(number))) if !valid(number) => {
            invalid("line", line, &directive[..last - 1])
        }
        Some((_, Some(_))) => Ok(()),
        _ if !valid(number) => invalid("line", last, directive),
        _ => Ok(()),
    }
}

impl<'s> Scanner<'s> {
    pub(crate) fn new(src: &'s str) -> Scan<Self> {
        let bytes = src.as_bytes();
        let start = if src.starts_with(BOM) {
            BOM.len_utf8()
        } else {
            0
        };
        if let Some(nul) = memchr::memchr(0, bytes) {
            return error(nul, "illegal character NUL");
        }
        if let Some(bom) = memchr::memmem::find(&bytes[start..], b"\xEF\xBB\xBF") {
            return error(start + bom, "illegal byte order mark");
        }
        Ok(Self {
            src,
            bytes,
            offset: start,
            start,
            line: 1,
            lines: Lines::new(src),
            insert_semicolon: false,
            pending_newline: None,
            automatic_semicolon: false,
            has_carriage_returns: memchr::memchr(b'\r', bytes).is_some(),
        })
    }

    pub(crate) const fn pos(&self) -> Pos {
        Pos::on_line(self.start, self.line)
    }

    pub(crate) const fn end(&self) -> Pos {
        Pos::on_line(self.offset, self.current_line())
    }

    pub(crate) const fn line(&self) -> u32 {
        self.line
    }

    pub(crate) const fn current_line(&self) -> u32 {
        self.lines.count() as u32
    }

    pub(crate) const fn at_automatic_semicolon(&self) -> bool {
        self.automatic_semicolon
    }

    pub(crate) const fn lines(&self) -> &Lines {
        &self.lines
    }

    pub(crate) fn into_lines(self) -> Lines {
        self.lines
    }

    pub(crate) fn merge_lines(&mut self, merge: impl FnOnce(&mut MergedLines<'_>)) -> u32 {
        let mut lines = MergedLines::new(&mut self.lines);
        merge(&mut lines);
        let merged = lines.apply(self.offset) as u32;
        self.line -= merged;
        merged
    }

    pub(crate) fn text(&self, token: Token) -> Cow<'s, str> {
        let text = &self.src[self.start..self.offset];
        match token {
            Token::Comment if self.has_carriage_returns => {
                if text.starts_with("//") {
                    strip_carriage_returns(text.strip_suffix('\r').unwrap_or(text), false)
                } else {
                    strip_carriage_returns(text, true)
                }
            }
            Token::String if self.has_carriage_returns && text.starts_with('`') => {
                strip_carriage_returns(text, false)
            }
            _ => Cow::Borrowed(text),
        }
    }

    pub(crate) fn source_text(&self) -> &'s str {
        &self.src[self.start..self.offset]
    }

    fn peek(&self) -> u8 {
        self.byte(0)
    }

    fn byte(&self, ahead: usize) -> u8 {
        self.bytes.get(self.offset + ahead).copied().unwrap_or(0)
    }

    fn char(&self) -> Option<char> {
        self.src[self.offset..].chars().next()
    }

    fn eat(&mut self, byte: u8) -> bool {
        let matched = self.peek() == byte;
        self.offset += usize::from(matched);
        matched
    }

    fn skip_whitespace(&mut self) {
        loop {
            let blanks = swar::blank_length(swar::load(self.bytes, self.offset));
            self.offset += blanks;
            if blanks == swar::WORD {
                continue;
            }
            if self.insert_semicolon || self.bytes.get(self.offset) != Some(&b'\n') {
                return;
            }
            self.offset += 1;
            self.lines.start_at(self.offset);
        }
    }

    pub(crate) fn scan(&mut self) -> Scan<Token> {
        if let Some(newline) = self.pending_newline {
            self.pending_newline = None;
            self.start = newline;
            self.automatic_semicolon = true;
            return Ok(Token::Semicolon);
        }
        self.skip_whitespace();
        let start = self.offset;
        self.start = start;
        self.line = self.current_line();
        let Some(first) = self.bytes.get(start).copied() else {
            self.automatic_semicolon = mem::take(&mut self.insert_semicolon);
            return Ok(if self.automatic_semicolon {
                Token::Semicolon
            } else {
                Token::Eof
            });
        };
        if IDENT_BYTE[usize::from(first)] && !first.is_ascii_digit() {
            return Ok(self.identifier(start));
        }
        self.symbol(start, first)
    }

    fn symbol(&mut self, start: usize, first: u8) -> Scan<Token> {
        if first.is_ascii_digit() || first == b'.' && self.byte(1).is_ascii_digit() {
            self.insert_semicolon = true;
            return self.number();
        }
        if first >= 0x80 && self.char().is_some_and(is_letter) {
            return Ok(self.identifier(start));
        }
        self.offset += 1;
        let semicolon_before = mem::take(&mut self.insert_semicolon);
        let token = match first {
            b'\n' => {
                self.lines.start_at(self.offset);
                self.automatic_semicolon = true;
                return Ok(Token::Semicolon);
            }
            b'"' => {
                self.insert_semicolon = true;
                self.string(start)?;
                return Ok(Token::String);
            }
            b'\'' => {
                self.insert_semicolon = true;
                self.rune(start)?;
                return Ok(Token::Char);
            }
            b'`' => {
                self.insert_semicolon = true;
                let Some(length) = memchr::memchr(b'`', &self.bytes[self.offset..]) else {
                    return error(start, "raw string literal not terminated");
                };
                self.offset += length + 1;
                self.lines
                    .start_after_newlines(&self.bytes[start..self.offset], start);
                return Ok(Token::String);
            }
            b'/' if matches!(self.peek(), b'/' | b'*') => {
                self.comment(start, semicolon_before)?;
                return Ok(Token::Comment);
            }
            b';' => {
                self.automatic_semicolon = false;
                return Ok(Token::Semicolon);
            }
            _ => self.operator(first),
        };
        let Some(token) = token else {
            return self.illegal_character(start);
        };
        self.insert_semicolon = matches!(
            token,
            Token::RParen | Token::RBrack | Token::RBrace | Token::Inc | Token::Dec
        );
        Ok(token)
    }

    #[cold]
    fn illegal_character(&mut self, start: usize) -> Scan<Token> {
        self.offset = start;
        let c = self.char();
        if matches!(c, Some('\u{201C}' | '\u{201D}')) {
            error(
                start,
                format!(
                    "curly quotation mark '{}' (use neutral '\"')",
                    c.unwrap_or_default()
                ),
            )
        } else {
            error(start, format!("illegal character {}", code_point(c)))
        }
    }

    fn identifier(&mut self, start: usize) -> Token {
        let word = swar::load(self.bytes, start);
        let length = swar::identifier_length(word);
        self.offset = start + length;
        let token = if length < swar::WORD && self.peek() < 0x80 {
            Token::short_keyword(swar::first_bytes(word, length))
        } else {
            self.long_identifier();
            Token::lookup(&self.src[start..self.offset])
        };
        self.insert_semicolon = matches!(
            token,
            Token::Ident | Token::Break | Token::Continue | Token::Fallthrough | Token::Return
        );
        token
    }

    fn long_identifier(&mut self) {
        loop {
            let length = swar::identifier_length(swar::load(self.bytes, self.offset));
            self.offset += length;
            if length == swar::WORD {
                continue;
            }
            if self.peek() < 0x80 {
                return;
            }
            match self.char() {
                Some(c) if is_letter(c) || is_digit(c) => self.offset += c.len_utf8(),
                _ => return,
            }
        }
    }

    fn operator(&mut self, first: u8) -> Option<Token> {
        Some(match first {
            b':' => self.assign(Token::Colon, Token::Define),
            b'.' => {
                if self.peek() == b'.' && self.byte(1) == b'.' {
                    self.offset += 2;
                    Token::Ellipsis
                } else {
                    Token::Period
                }
            }
            b',' => Token::Comma,
            b'(' => Token::LParen,
            b')' => Token::RParen,
            b'[' => Token::LBrack,
            b']' => Token::RBrack,
            b'{' => Token::LBrace,
            b'}' => Token::RBrace,
            b'+' => self.double(b'+', Token::Inc, Token::Add, Token::AddAssign),
            b'-' => self.double(b'-', Token::Dec, Token::Sub, Token::SubAssign),
            b'*' => self.assign(Token::Mul, Token::MulAssign),
            b'/' => self.assign(Token::Quo, Token::QuoAssign),
            b'%' => self.assign(Token::Rem, Token::RemAssign),
            b'^' => self.assign(Token::Xor, Token::XorAssign),
            b'=' => self.assign(Token::Assign, Token::Eql),
            b'!' => self.assign(Token::Not, Token::Neq),
            b'~' => Token::Tilde,
            b'<' => {
                if self.eat(b'-') {
                    Token::Arrow
                } else if self.eat(b'<') {
                    self.assign(Token::Shl, Token::ShlAssign)
                } else {
                    self.assign(Token::Lss, Token::Leq)
                }
            }
            b'>' => {
                if self.eat(b'>') {
                    self.assign(Token::Shr, Token::ShrAssign)
                } else {
                    self.assign(Token::Gtr, Token::Geq)
                }
            }
            b'&' => {
                if self.eat(b'^') {
                    self.assign(Token::AndNot, Token::AndNotAssign)
                } else {
                    self.double(b'&', Token::LAnd, Token::And, Token::AndAssign)
                }
            }
            b'|' => self.double(b'|', Token::LOr, Token::Or, Token::OrAssign),
            _ => return None,
        })
    }

    fn assign(&mut self, plain: Token, assigned: Token) -> Token {
        if self.eat(b'=') { assigned } else { plain }
    }

    fn double(&mut self, byte: u8, doubled: Token, plain: Token, assigned: Token) -> Token {
        if self.eat(byte) {
            doubled
        } else {
            self.assign(plain, assigned)
        }
    }

    fn comment(&mut self, start: usize, semicolon_before: bool) -> Scan<()> {
        let rest = &self.bytes[self.offset + 1..];
        if self.peek() == b'/' {
            self.insert_semicolon = semicolon_before;
            let length = memchr::memchr(b'\n', rest).unwrap_or(rest.len());
            self.offset += 1 + length;
            let text = &self.src[start..self.offset];
            let text = text.strip_suffix('\r').unwrap_or(text);
            if start == 0 || self.bytes[start - 1] == b'\n' {
                check_line_directive(start, text)?;
            }
            return Ok(());
        }
        let Some(length) = memchr::memmem::find(rest, b"*/") else {
            return error(start, "comment not terminated");
        };
        self.offset += 1 + length + 2;
        let text = &self.src[start..self.offset];
        match memchr::memchr(b'\n', text.as_bytes()) {
            Some(newline) => {
                self.lines
                    .start_after_newlines(&self.bytes[start..self.offset], start);
                if semicolon_before {
                    self.pending_newline = Some(start + newline);
                }
            }
            None => self.insert_semicolon = semicolon_before,
        }
        check_line_directive(start, &text[..text.len() - 2])
    }

    fn digits(&mut self, base: u8, invalid: &mut Option<usize>) -> (bool, bool) {
        let mut digits = false;
        let mut separators = false;
        loop {
            let byte = self.peek();
            if byte == b'_' {
                separators = true;
            } else if byte.is_ascii_digit() || base == 16 && byte.is_ascii_hexdigit() {
                digits = true;
                if base <= 10 && byte >= b'0' + base && invalid.is_none() {
                    *invalid = Some(self.offset);
                }
            } else {
                return (digits, separators);
            }
            self.offset += 1;
        }
    }

    fn number(&mut self) -> Scan<Token> {
        let start = self.offset;
        let mut token = Token::Int;
        let mut base = 10;
        let mut prefix = 0;
        let mut has_digits = false;
        let mut has_separators = false;
        let mut invalid = None;
        if self.peek() != b'.' {
            if self.eat(b'0') {
                (base, prefix) = match self.peek().to_ascii_lowercase() {
                    b'x' => (16, b'x'),
                    b'o' => (8, b'o'),
                    b'b' => (2, b'b'),
                    _ => (8, b'0'),
                };
                if prefix == b'0' {
                    has_digits = true;
                } else {
                    self.offset += 1;
                }
            }
            let (digits, separators) = self.digits(base, &mut invalid);
            has_digits |= digits;
            has_separators |= separators;
        }
        if self.peek() == b'.' {
            token = Token::Float;
            if matches!(prefix, b'o' | b'b') {
                return error(
                    self.offset,
                    format!("invalid radix point in {}", literal_name(prefix)),
                );
            }
            self.offset += 1;
            let (digits, separators) = self.digits(base, &mut invalid);
            has_digits |= digits;
            has_separators |= separators;
        }
        if !has_digits {
            return error(
                self.offset,
                format!("{} has no digits", literal_name(prefix)),
            );
        }
        let exponent = self.peek();
        match exponent.to_ascii_lowercase() {
            letter @ (b'e' | b'p') => {
                if letter == b'e' && !matches!(prefix, 0 | b'0') || letter == b'p' && prefix != b'x'
                {
                    let needed = if letter == b'e' {
                        "decimal"
                    } else {
                        "hexadecimal"
                    };
                    return error(
                        self.offset,
                        format!(
                            "'{}' exponent requires {needed} mantissa",
                            char::from(exponent)
                        ),
                    );
                }
                self.offset += 1;
                token = Token::Float;
                if matches!(self.peek(), b'+' | b'-') {
                    self.offset += 1;
                }
                let (digits, separators) = self.digits(10, &mut None);
                has_separators |= separators;
                if !digits {
                    return error(self.offset, "exponent has no digits");
                }
            }
            _ if prefix == b'x' && token == Token::Float => {
                return error(self.offset, "hexadecimal mantissa requires a 'p' exponent");
            }
            _ => {}
        }
        if self.eat(b'i') {
            token = Token::Imag;
        }
        if let (Token::Int, Some(offset)) = (token, invalid) {
            return error(
                offset,
                format!(
                    "invalid digit '{}' in {}",
                    char::from(self.bytes[offset]),
                    literal_name(prefix)
                ),
            );
        }
        if has_separators && let Some(index) = invalid_separator(&self.bytes[start..self.offset]) {
            return error(start + index, "'_' must separate successive digits");
        }
        Ok(token)
    }

    fn escape(&mut self, quote: u8) -> Scan<()> {
        let start = self.offset;
        let byte = self.peek();
        let (length, base, max) = match byte {
            b'a' | b'b' | b'f' | b'n' | b'r' | b't' | b'v' | b'\\' => {
                self.offset += 1;
                return Ok(());
            }
            _ if byte == quote => {
                self.offset += 1;
                return Ok(());
            }
            b'0'..=b'7' => (3, 8, 255),
            b'x' => (2, 16, 255),
            b'u' => (4, 16, 0x0010_FFFF),
            b'U' => (8, 16, 0x0010_FFFF),
            _ if self.offset == self.bytes.len() => {
                return error(start, "escape sequence not terminated");
            }
            _ => return error(start, "unknown escape sequence"),
        };
        if base == 16 {
            self.offset += 1;
        }
        let mut value: u32 = 0;
        for _ in 0..length {
            let Some(digit) = char::from(self.peek()).to_digit(base) else {
                return match self.char() {
                    None => error(self.offset, "escape sequence not terminated"),
                    c => error(
                        self.offset,
                        format!("illegal character {} in escape sequence", code_point(c)),
                    ),
                };
            };
            value = value.wrapping_mul(base).wrapping_add(digit);
            self.offset += 1;
        }
        if value > max || (0xD800..0xE000).contains(&value) {
            return error(start, "escape sequence is invalid Unicode code point");
        }
        Ok(())
    }

    fn string(&mut self, start: usize) -> Scan<()> {
        loop {
            let rest = &self.bytes[self.offset..];
            let short = &rest[..rest.len().min(SHORT_STRING)];
            let special = short
                .iter()
                .position(|byte| !PLAIN_STRING_BYTE[usize::from(*byte)])
                .or_else(|| {
                    memchr::memchr3(b'"', b'\\', b'\n', &rest[short.len()..])
                        .map(|length| short.len() + length)
                });
            let Some(length) = special else {
                return error(start, "string literal not terminated");
            };
            self.offset += length + 1;
            match rest[length] {
                b'"' => return Ok(()),
                b'\\' => self.escape(b'"')?,
                _ => return error(start, "string literal not terminated"),
            }
        }
    }

    fn rune(&mut self, start: usize) -> Scan<()> {
        let mut count = 0;
        loop {
            match self.char() {
                None | Some('\n') => return error(start, "rune literal not terminated"),
                Some('\'') => {
                    self.offset += 1;
                    break;
                }
                Some('\\') => {
                    self.offset += 1;
                    self.escape(b'\'')?;
                }
                Some(c) => self.offset += c.len_utf8(),
            }
            count += 1;
        }
        if count == 1 {
            Ok(())
        } else {
            error(start, "illegal rune literal")
        }
    }
}
