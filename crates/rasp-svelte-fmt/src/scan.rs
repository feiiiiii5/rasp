#[derive(Debug, Default)]
pub(crate) struct Scan {
    pub(crate) end: usize,
    pub(crate) words: Vec<(usize, Word)>,
    pub(crate) commas: Vec<usize>,
    pub(crate) type_commas: Vec<usize>,
    pub(crate) opens: Vec<usize>,
    pub(crate) comments: bool,
    pub(crate) line_comments: bool,
    pub(crate) open_comment: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Word {
    As,
    Then,
    Catch,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Before {
    Operand,
    Operator,
}

const HEAD_WORDS: [&str; 4] = ["if", "while", "for", "with"];

const OPERATOR_WORDS: [&str; 13] = [
    "return",
    "typeof",
    "case",
    "in",
    "delete",
    "void",
    "instanceof",
    "new",
    "do",
    "else",
    "yield",
    "await",
    "throw",
];

struct Scanner<'t> {
    bytes: &'t [u8],
    text: &'t str,
    at: usize,
    before: Before,
    angles: usize,
    head: bool,
    member: bool,
    scan: Scan,
}

pub(crate) fn scan(text: &str, start: usize) -> Option<Scan> {
    let mut scanner = Scanner {
        bytes: text.as_bytes(),
        text,
        at: start,
        before: Before::Operator,
        angles: 0,
        head: false,
        member: false,
        scan: Scan::default(),
    };
    scanner.run(b'}')?;
    scanner.scan.end = scanner.at;
    Some(scanner.scan)
}

pub(crate) fn scan_all(text: &str) -> Option<Scan> {
    let mut scanner = Scanner {
        bytes: text.as_bytes(),
        text,
        at: 0,
        before: Before::Operator,
        angles: 0,
        head: false,
        member: false,
        scan: Scan::default(),
    };
    scanner.run(0)?;
    scanner.scan.end = scanner.at;
    Some(scanner.scan)
}

fn is_word_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'$') || byte >= 0x80
}

impl Scanner<'_> {
    fn peek(&self, ahead: usize) -> u8 {
        self.bytes.get(self.at + ahead).copied().unwrap_or(0)
    }

    fn run(&mut self, close: u8) -> Option<()> {
        let mut stack: Vec<(u8, bool)> = Vec::new();
        loop {
            let Some(&byte) = self.bytes.get(self.at) else {
                return (close == 0 && stack.is_empty()).then_some(());
            };
            let is_comment = byte == b'/' && matches!(self.peek(1), b'/' | b'*');
            if !is_comment && !byte.is_ascii_whitespace() && !is_word_byte(byte) && byte != b'(' {
                self.head = false;
            }
            if !is_comment && !byte.is_ascii_whitespace() && !is_word_byte(byte) {
                self.member = byte == b'#'
                    || byte == b'.'
                        && !self
                            .bytes
                            .get(..=self.at)
                            .is_some_and(|read| read.ends_with(b"..."));
            }
            match byte {
                b'}' if stack.is_empty() && close == b'}' => return Some(()),
                b'(' | b'[' | b'{' => {
                    if stack.is_empty() && byte == b'(' {
                        self.scan.opens.push(self.at);
                    }
                    let close = match byte {
                        b'(' => b')',
                        b'[' => b']',
                        _ => b'}',
                    };
                    let head = std::mem::take(&mut self.head) && byte == b'(';
                    stack.push((close, head));
                    self.at += 1;
                    self.before = Before::Operator;
                }
                b')' | b']' | b'}' => {
                    let (close, head) = stack.pop()?;
                    if close != byte {
                        return None;
                    }
                    self.at += 1;
                    self.head = false;
                    self.before = if head {
                        Before::Operator
                    } else {
                        Before::Operand
                    };
                }
                b'\'' | b'"' => self.string(byte)?,
                b'`' => self.template()?,
                b'/' if self.peek(1) == b'/' => {
                    self.scan.comments = true;
                    self.scan.line_comments = true;
                    let end = memchr::memchr(b'\n', self.bytes.get(self.at..)?);
                    self.scan.open_comment = end.is_none();
                    self.at += end.unwrap_or(self.bytes.len() - self.at);
                }
                b'/' if self.peek(1) == b'*' => {
                    self.scan.comments = true;
                    let rest = self.bytes.get(self.at + 2..)?;
                    self.at += memchr::memmem::find(rest, b"*/")? + 4;
                }
                b'/' if self.before == Before::Operator => self.regex()?,
                b'+' | b'-' if self.peek(1) == byte => self.at += 2,
                b'!' if self.before == Before::Operand && self.peek(1) != b'=' => self.at += 1,
                b'<' if stack.is_empty() => {
                    self.at += 1;
                    self.angles += 1;
                    self.before = Before::Operator;
                }
                b'>' if stack.is_empty() => {
                    let is_arrow = self.at > 0 && self.bytes.get(self.at - 1) == Some(&b'=');
                    let closes_type = self.angles > 0 && !is_arrow;
                    self.angles -= usize::from(closes_type);
                    self.at += 1;
                    self.before = if closes_type {
                        Before::Operand
                    } else {
                        Before::Operator
                    };
                }
                b',' => {
                    if stack.is_empty() {
                        self.scan.commas.push(self.at);
                        if self.angles > 0 {
                            self.scan.type_commas.push(self.at);
                        }
                    }
                    self.at += 1;
                    self.before = Before::Operator;
                }
                _ if is_word_byte(byte) => self.word(stack.is_empty()),
                b' ' | b'\t' | b'\n' | b'\r' | b'\x0c' => self.at += 1,
                _ => {
                    self.at += 1;
                    self.before = Before::Operator;
                }
            }
        }
    }

    fn word(&mut self, top: bool) {
        let start = self.at;
        while is_word_byte(self.peek(0)) {
            self.at += 1;
        }
        let word = self.text.get(start..self.at).unwrap_or_default();
        let is_property = std::mem::take(&mut self.member);
        if is_property {
            self.head = false;
            self.before = Before::Operand;
            return;
        }
        if word != "await" {
            self.head = HEAD_WORDS.contains(&word);
        }
        if top && self.before == Before::Operand {
            let found = match word {
                "as" => Some(Word::As),
                "then" => Some(Word::Then),
                "catch" => Some(Word::Catch),
                _ => None,
            };
            if let Some(found) = found {
                self.scan.words.push((start, found));
                self.before = Before::Operator;
                return;
            }
        }
        let joins_a_loop = word == "of" && self.before == Before::Operand;
        self.before = if joins_a_loop || OPERATOR_WORDS.contains(&word) {
            Before::Operator
        } else {
            Before::Operand
        };
    }

    fn string(&mut self, quote: u8) -> Option<()> {
        self.at += 1;
        loop {
            match *self.bytes.get(self.at)? {
                b'\\' => self.at += 2,
                byte => {
                    self.at += 1;
                    if byte == quote {
                        self.before = Before::Operand;
                        return Some(());
                    }
                }
            }
        }
    }

    fn template(&mut self) -> Option<()> {
        self.at += 1;
        loop {
            match *self.bytes.get(self.at)? {
                b'\\' => self.at += 2,
                b'`' => {
                    self.at += 1;
                    self.before = Before::Operand;
                    return Some(());
                }
                b'$' if self.peek(1) == b'{' => {
                    self.at += 2;
                    let saved = std::mem::take(&mut self.scan);
                    self.before = Before::Operator;
                    self.run(b'}')?;
                    let comments = self.scan.comments;
                    let line_comments = self.scan.line_comments;
                    self.scan = saved;
                    self.scan.comments |= comments;
                    self.scan.line_comments |= line_comments;
                    self.at += 1;
                }
                _ => self.at += 1,
            }
        }
    }

    fn regex(&mut self) -> Option<()> {
        self.at += 1;
        let mut in_class = false;
        loop {
            match *self.bytes.get(self.at)? {
                b'\\' => self.at += 2,
                b'\n' => return None,
                b'[' => {
                    in_class = true;
                    self.at += 1;
                }
                b']' => {
                    in_class = false;
                    self.at += 1;
                }
                b'/' if !in_class => {
                    self.at += 1;
                    while is_word_byte(self.peek(0)) {
                        self.at += 1;
                    }
                    self.before = Before::Operand;
                    return Some(());
                }
                _ => self.at += 1,
            }
        }
    }
}
