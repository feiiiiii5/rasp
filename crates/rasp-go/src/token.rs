use crate::swar;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Token {
    Illegal,
    Eof,
    Comment,
    Ident,
    Int,
    Float,
    Imag,
    Char,
    String,
    Add,
    AddAssign,
    Sub,
    SubAssign,
    Mul,
    MulAssign,
    Quo,
    QuoAssign,
    Rem,
    RemAssign,
    And,
    AndAssign,
    Or,
    OrAssign,
    Xor,
    XorAssign,
    Shl,
    ShlAssign,
    Shr,
    ShrAssign,
    AndNot,
    AndNotAssign,
    LAnd,
    LOr,
    Arrow,
    Inc,
    Dec,
    Eql,
    Lss,
    Gtr,
    Assign,
    Not,
    Neq,
    Leq,
    Geq,
    Define,
    Ellipsis,
    LParen,
    LBrack,
    LBrace,
    Comma,
    Period,
    RParen,
    RBrack,
    RBrace,
    Semicolon,
    Colon,
    Tilde,
    Break,
    Case,
    Chan,
    Const,
    Continue,
    Default,
    Defer,
    Else,
    Fallthrough,
    For,
    Func,
    Go,
    Goto,
    If,
    Import,
    Interface,
    Map,
    Package,
    Range,
    Return,
    Select,
    Struct,
    Switch,
    Type,
    Var,
}

impl Token {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Illegal => "ILLEGAL",
            Self::Eof => "EOF",
            Self::Comment => "COMMENT",
            Self::Ident => "IDENT",
            Self::Int => "INT",
            Self::Float => "FLOAT",
            Self::Imag => "IMAG",
            Self::Char => "CHAR",
            Self::String => "STRING",
            Self::Add => "+",
            Self::AddAssign => "+=",
            Self::Sub => "-",
            Self::SubAssign => "-=",
            Self::Mul => "*",
            Self::MulAssign => "*=",
            Self::Quo => "/",
            Self::QuoAssign => "/=",
            Self::Rem => "%",
            Self::RemAssign => "%=",
            Self::And => "&",
            Self::AndAssign => "&=",
            Self::Or => "|",
            Self::OrAssign => "|=",
            Self::Xor => "^",
            Self::XorAssign => "^=",
            Self::Shl => "<<",
            Self::ShlAssign => "<<=",
            Self::Shr => ">>",
            Self::ShrAssign => ">>=",
            Self::AndNot => "&^",
            Self::AndNotAssign => "&^=",
            Self::LAnd => "&&",
            Self::LOr => "||",
            Self::Arrow => "<-",
            Self::Inc => "++",
            Self::Dec => "--",
            Self::Eql => "==",
            Self::Lss => "<",
            Self::Gtr => ">",
            Self::Assign => "=",
            Self::Not => "!",
            Self::Neq => "!=",
            Self::Leq => "<=",
            Self::Geq => ">=",
            Self::Define => ":=",
            Self::Ellipsis => "...",
            Self::LParen => "(",
            Self::LBrack => "[",
            Self::LBrace => "{",
            Self::Comma => ",",
            Self::Period => ".",
            Self::RParen => ")",
            Self::RBrack => "]",
            Self::RBrace => "}",
            Self::Semicolon => ";",
            Self::Colon => ":",
            Self::Tilde => "~",
            Self::Break => "break",
            Self::Case => "case",
            Self::Chan => "chan",
            Self::Const => "const",
            Self::Continue => "continue",
            Self::Default => "default",
            Self::Defer => "defer",
            Self::Else => "else",
            Self::Fallthrough => "fallthrough",
            Self::For => "for",
            Self::Func => "func",
            Self::Go => "go",
            Self::Goto => "goto",
            Self::If => "if",
            Self::Import => "import",
            Self::Interface => "interface",
            Self::Map => "map",
            Self::Package => "package",
            Self::Range => "range",
            Self::Return => "return",
            Self::Select => "select",
            Self::Struct => "struct",
            Self::Switch => "switch",
            Self::Type => "type",
            Self::Var => "var",
        }
    }

    pub const fn padded_str(self) -> &'static [u8; LONGEST_TOKEN] {
        &PADDED[self as usize]
    }

    pub fn short_keyword(word: u64) -> Self {
        let (keyword, token) = KEYWORDS[keyword_slot(word)];
        if keyword == word { token } else { Self::Ident }
    }

    pub fn lookup(name: &str) -> Self {
        match name {
            "fallthrough" => Self::Fallthrough,
            "interface" => Self::Interface,
            _ if name.len() <= swar::WORD => Self::short_keyword(swar::load(name.as_bytes(), 0)),
            _ => Self::Ident,
        }
    }

    pub const fn is_literal(self) -> bool {
        matches!(
            self,
            Self::Ident | Self::Int | Self::Float | Self::Imag | Self::Char | Self::String
        )
    }

    pub const fn precedence(self) -> u8 {
        match self {
            Self::LOr => 1,
            Self::LAnd => 2,
            Self::Eql | Self::Neq | Self::Lss | Self::Leq | Self::Gtr | Self::Geq => 3,
            Self::Add | Self::Sub | Self::Or | Self::Xor => 4,
            Self::Mul
            | Self::Quo
            | Self::Rem
            | Self::Shl
            | Self::Shr
            | Self::And
            | Self::AndNot => 5,
            _ => LOWEST_PRECEDENCE,
        }
    }
}

pub const LOWEST_PRECEDENCE: u8 = 0;
pub const UNARY_PRECEDENCE: u8 = 6;
pub const HIGHEST_PRECEDENCE: u8 = 7;

pub const LONGEST_TOKEN: usize = 16;

const ALL: [Token; 82] = [
    Token::Illegal,
    Token::Eof,
    Token::Comment,
    Token::Ident,
    Token::Int,
    Token::Float,
    Token::Imag,
    Token::Char,
    Token::String,
    Token::Add,
    Token::AddAssign,
    Token::Sub,
    Token::SubAssign,
    Token::Mul,
    Token::MulAssign,
    Token::Quo,
    Token::QuoAssign,
    Token::Rem,
    Token::RemAssign,
    Token::And,
    Token::AndAssign,
    Token::Or,
    Token::OrAssign,
    Token::Xor,
    Token::XorAssign,
    Token::Shl,
    Token::ShlAssign,
    Token::Shr,
    Token::ShrAssign,
    Token::AndNot,
    Token::AndNotAssign,
    Token::LAnd,
    Token::LOr,
    Token::Arrow,
    Token::Inc,
    Token::Dec,
    Token::Eql,
    Token::Lss,
    Token::Gtr,
    Token::Assign,
    Token::Not,
    Token::Neq,
    Token::Leq,
    Token::Geq,
    Token::Define,
    Token::Ellipsis,
    Token::LParen,
    Token::LBrack,
    Token::LBrace,
    Token::Comma,
    Token::Period,
    Token::RParen,
    Token::RBrack,
    Token::RBrace,
    Token::Semicolon,
    Token::Colon,
    Token::Tilde,
    Token::Break,
    Token::Case,
    Token::Chan,
    Token::Const,
    Token::Continue,
    Token::Default,
    Token::Defer,
    Token::Else,
    Token::Fallthrough,
    Token::For,
    Token::Func,
    Token::Go,
    Token::Goto,
    Token::If,
    Token::Import,
    Token::Interface,
    Token::Map,
    Token::Package,
    Token::Range,
    Token::Return,
    Token::Select,
    Token::Struct,
    Token::Switch,
    Token::Type,
    Token::Var,
];

const PADDED: [[u8; LONGEST_TOKEN]; ALL.len()] = {
    let mut table = [[b' '; LONGEST_TOKEN]; ALL.len()];
    let mut index = 0;
    while index < ALL.len() {
        let text = ALL[index].as_str().as_bytes();
        let mut byte = 0;
        while byte < text.len() {
            table[ALL[index] as usize][byte] = text[byte];
            byte += 1;
        }
        index += 1;
    }
    table
};

const KEYWORD_SLOTS: usize = 32;
const KEYWORD_SPREAD: u64 = 0x59C6_D398_6B2B_AA93;

const fn keyword_slot(word: u64) -> usize {
    (word.wrapping_mul(KEYWORD_SPREAD) >> (u64::BITS - KEYWORD_SLOTS.trailing_zeros())) as usize
}

const KEYWORDS: [(u64, Token); KEYWORD_SLOTS] = {
    let mut table = [(0, Token::Ident); KEYWORD_SLOTS];
    let mut index = Token::Break as usize;
    while index < ALL.len() {
        let text = ALL[index].as_str().as_bytes();
        if text.len() <= swar::WORD {
            let mut word = 0;
            let mut byte = 0;
            while byte < text.len() {
                word |= (text[byte] as u64) << (byte * 8);
                byte += 1;
            }
            table[keyword_slot(word)] = (word, ALL[index]);
        }
        index += 1;
    }
    table
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_keyword_is_found() {
        for (index, token) in ALL.iter().enumerate() {
            assert_eq!(*token as usize, index);
            let text = token.as_str();
            assert!(token.padded_str().starts_with(text.as_bytes()));
            if index >= Token::Break as usize {
                assert_eq!(Token::lookup(text), *token);
                assert_eq!(Token::lookup(&format!("{text}x")), Token::Ident);
                assert_eq!(Token::lookup(&text[1..]), Token::Ident);
            }
        }
        assert_eq!(Token::lookup(""), Token::Ident);
        assert_eq!(Token::lookup("x"), Token::Ident);
    }
}
