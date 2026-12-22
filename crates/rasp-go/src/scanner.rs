use std::borrow::Cow;

use crate::source::Pos;
use crate::token::Token;
use crate::unicode::{is_digit, is_letter};

const BOM: char = '\u{FEFF}';

const MAX_DIRECTIVE_NUMBER: u64 = 1 << 30;

#[derive(Debug)]
pub(crate) struct ScanError {
    pub(crate) offset: usize,
    pub(crate) message: String,
}

type Scan<T> = Result<T, ScanError>;

#[derive(Debug)]
pub(crate) struct Lexeme<'s> {
    pub(crate) pos: Pos,
    pub(crate) end: Pos,
    pub(crate) token: Token,
    pub(crate) text: Cow<'s, str>,
}

#[derive(Debug)]
pub(crate) struct Scanner<'s> {
    src: &'s str,
    bytes: &'s [u8],
    offset: usize,
    insert_semicolon: bool,
    pending_newline: Option<usize>,
}

fn error<T>(offset: usize, message: impl Into<String>) -> Scan<T> {
    Err(ScanError {
        offset,
        message: message.into(),
    })
}

const fn is_ident_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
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
            insert_semicolon: false,
            pending_newline: None,
        })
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
        while let Some(byte) = self.bytes.get(self.offset) {
            match byte {
                b' ' | b'\t' | b'\r' => self.offset += 1,
                b'\n' if !self.insert_semicolon => self.offset += 1,
                _ => break,
            }
        }
    }

    pub(crate) fn scan(&mut self) -> Scan<Lexeme<'s>> {
        if let Some(newline) = self.pending_newline.take() {
            return Ok(Lexeme {
                pos: Pos::from_offset(newline),
                end: Pos::from_offset(newline + 1),
                token: Token::Semicolon,
                text: Cow::Borrowed("\n"),
            });
        }
        self.skip_whitespace();
        let start = self.offset;
        let (token, text) = self.token(start)?;
        Ok(Lexeme {
            pos: Pos::from_offset(start),
            end: Pos::from_offset(self.offset),
            token,
            text,
        })
    }

    fn token(&mut self, start: usize) -> Scan<(Token, Cow<'s, str>)> {
        let Some(first) = self.bytes.get(start).copied() else {
            if self.insert_semicolon {
                self.insert_semicolon = false;
                return Ok((Token::Semicolon, Cow::Borrowed("\n")));
            }
            return Ok((Token::Eof, Cow::Borrowed("")));
        };
        if is_ident_byte(first) && !first.is_ascii_digit()
            || first >= 0x80 && self.char().is_some_and(is_letter)
        {
            return Ok(self.identifier(start));
        }
        if first.is_ascii_digit() || first == b'.' && self.byte(1).is_ascii_digit() {
            self.insert_semicolon = true;
            let token = self.number()?;
            return Ok((token, Cow::Borrowed(&self.src[start..self.offset])));
        }
        self.offset += 1;
        let semicolon_before = self.insert_semicolon;
        self.insert_semicolon = false;
        let token = match first {
            b'\n' => return Ok((Token::Semicolon, Cow::Borrowed("\n"))),
            b'"' => {
                self.insert_semicolon = true;
                self.string(start)?;
                return Ok((Token::String, Cow::Borrowed(&self.src[start..self.offset])));
            }
            b'\'' => {
                self.insert_semicolon = true;
                self.rune(start)?;
                return Ok((Token::Char, Cow::Borrowed(&self.src[start..self.offset])));
            }
            b'`' => {
                self.insert_semicolon = true;
                let Some(length) = memchr::memchr(b'`', &self.bytes[self.offset..]) else {
                    return error(start, "raw string literal not terminated");
                };
                self.offset += length + 1;
                let text = strip_carriage_returns(&self.src[start..self.offset], false);
                return Ok((Token::String, text));
            }
            b'/' if matches!(self.peek(), b'/' | b'*') => {
                let text = self.comment(start, semicolon_before)?;
                return Ok((Token::Comment, text));
            }
            b';' => return Ok((Token::Semicolon, Cow::Borrowed(";"))),
            _ => self.operator(first),
        };
        let Some(token) = token else {
            self.offset = start;
            let c = self.char();
            return if matches!(c, Some('\u{201C}' | '\u{201D}')) {
                error(
                    start,
                    format!(
                        "curly quotation mark '{}' (use neutral '\"')",
                        c.unwrap_or_default()
                    ),
                )
            } else {
                error(start, format!("illegal character {}", code_point(c)))
            };
        };
        self.insert_semicolon = matches!(
            token,
            Token::RParen | Token::RBrack | Token::RBrace | Token::Inc | Token::Dec
        );
        Ok((token, Cow::Borrowed("")))
    }

    fn identifier(&mut self, start: usize) -> (Token, Cow<'s, str>) {
        loop {
            while self
                .bytes
                .get(self.offset)
                .is_some_and(|byte| is_ident_byte(*byte))
            {
                self.offset += 1;
            }
            if self.peek() < 0x80 {
                break;
            }
            match self.char() {
                Some(c) if is_letter(c) || is_digit(c) => self.offset += c.len_utf8(),
                _ => break,
            }
        }
        let name = &self.src[start..self.offset];
        let token = Token::lookup(name);
        self.insert_semicolon = matches!(
            token,
            Token::Ident | Token::Break | Token::Continue | Token::Fallthrough | Token::Return
        );
        (token, Cow::Borrowed(name))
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

    fn comment(&mut self, start: usize, semicolon_before: bool) -> Scan<Cow<'s, str>> {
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
            return Ok(strip_carriage_returns(text, false));
        }
        let Some(length) = memchr::memmem::find(rest, b"*/") else {
            return error(start, "comment not terminated");
        };
        self.offset += 1 + length + 2;
        let text = &self.src[start..self.offset];
        match memchr::memchr(b'\n', text.as_bytes()) {
            Some(newline) if semicolon_before => {
                self.pending_newline = Some(start + newline);
            }
            _ => self.insert_semicolon = semicolon_before,
        }
        check_line_directive(start, &text[..text.len() - 2])?;
        Ok(strip_carriage_returns(text, true))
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
            let Some(length) = memchr::memchr3(b'"', b'\\', b'\n', rest) else {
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
