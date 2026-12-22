use std::borrow::Cow;
use std::collections::BTreeSet;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::mem;

use crate::ast::{Decl, Expr, File, Spec, Stmt};
use crate::constraint;
use crate::literal::unquote;
use crate::scanner::Scanner;
use crate::source::Pos;
use crate::token::Token;
use crate::walk::{Visitor, walk_file};

#[derive(Default)]
struct Shape(DefaultHasher);

impl<'a, 's> Visitor<'a, 's> for Shape {
    fn expr(&mut self, expr: &'a Expr<'s>) -> bool {
        match expr {
            Expr::Paren(_) => return true,
            Expr::Chan(chan) => chan.dir.hash(&mut self.0),
            Expr::Unary(unary) => unary.op.hash(&mut self.0),
            Expr::Binary(binary) => binary.op.hash(&mut self.0),
            _ => {}
        }
        mem::discriminant(expr).hash(&mut self.0);
        true
    }

    fn leave_expr(&mut self, expr: &'a Expr<'s>) {
        if !matches!(expr, Expr::Paren(_)) {
            0_u8.hash(&mut self.0);
        }
    }

    fn stmt(&mut self, stmt: &'a Stmt<'s>) -> bool {
        match stmt {
            Stmt::Empty { .. } => return false,
            Stmt::Expr(_) => {}
            Stmt::Switch(_) | Stmt::TypeSwitch(_) => Token::Switch.hash(&mut self.0),
            _ => mem::discriminant(stmt).hash(&mut self.0),
        }
        true
    }

    fn leave_stmt(&mut self, stmt: &'a Stmt<'s>) {
        if !matches!(stmt, Stmt::Expr(_)) {
            1_u8.hash(&mut self.0);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Fingerprint {
    code: u64,
    comments: u64,
}

fn comment_letters(file: &File<'_>) -> u64 {
    file.comments
        .iter()
        .flat_map(|group| &group.list)
        .filter(|comment| {
            !constraint::is_plus_build(&comment.text) && !constraint::is_go_build(&comment.text)
        })
        .flat_map(|comment| comment.text.chars())
        .filter(|letter| letter.is_alphanumeric())
        .map(|letter| {
            let mixed = (u64::from(letter) ^ 0x9E37_79B9).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            mixed ^ (mixed >> 31)
        })
        .fold(0, u64::wrapping_add)
}

pub(crate) fn fingerprint(file: &File<'_>) -> Fingerprint {
    let mut shape = Shape::default();
    let imports: BTreeSet<(&str, Option<Vec<u8>>)> = file
        .decls
        .iter()
        .filter_map(|decl| match decl {
            Decl::Gen(decl) if decl.tok == Token::Import => Some(&decl.specs),
            _ => None,
        })
        .flatten()
        .filter_map(|spec| match spec {
            Spec::Import(spec) => Some((spec.local_name(), unquote(&spec.path.value))),
            _ => None,
        })
        .collect();
    if let Expr::Ident(name) = &file.name {
        name.name.hash(&mut shape.0);
    }
    imports.hash(&mut shape.0);
    walk_file(&mut shape, file);
    Fingerprint {
        code: shape.0.finish(),
        comments: comment_letters(file),
    }
}

pub(crate) fn body_start(file: &File<'_>) -> Pos {
    file.decls
        .iter()
        .find(|decl| !matches!(decl, Decl::Gen(decl) if decl.tok == Token::Import))
        .map_or(Pos(u32::MAX), Decl::pos)
}

struct Tokens<'s> {
    scanner: Scanner<'s>,
    start: Pos,
    comma: bool,
    held: Option<(Token, Cow<'s, str>)>,
}

impl<'s> Tokens<'s> {
    fn new(source: &'s str, start: Pos) -> Option<Self> {
        Some(Self {
            scanner: Scanner::new(source).ok()?,
            start,
            comma: false,
            held: None,
        })
    }

    fn next(&mut self) -> Option<(Token, Cow<'s, str>)> {
        if let Some(held) = self.held.take() {
            return Some(held);
        }
        loop {
            let lexeme = self.scanner.scan().ok()?;
            if lexeme.token != Token::Eof && lexeme.pos < self.start {
                continue;
            }
            let text = match lexeme.token {
                Token::Comment | Token::Semicolon | Token::LParen => continue,
                Token::RParen => {
                    self.comma = false;
                    continue;
                }
                Token::Comma => {
                    self.comma = true;
                    continue;
                }
                Token::Int | Token::Float | Token::Imag => Cow::Owned(
                    lexeme
                        .text
                        .to_ascii_lowercase()
                        .trim_start_matches(['0', '_'])
                        .to_owned(),
                ),
                _ if lexeme.token.is_literal() => lexeme.text,
                _ => Cow::Borrowed(""),
            };
            let token = (lexeme.token, text);
            let closes = matches!(lexeme.token, Token::RBrack | Token::RBrace);
            if mem::take(&mut self.comma) && !closes {
                self.held = Some(token);
                return Some((Token::Comma, Cow::Borrowed("")));
            }
            return Some(token);
        }
    }
}

pub(crate) fn same_tokens(before: (&str, Pos), after: (&str, Pos), simplified: bool) -> bool {
    let streams = (
        Tokens::new(before.0, before.1),
        Tokens::new(after.0, after.1),
    );
    let (Some(mut before), Some(mut after)) = streams else {
        return false;
    };
    while let Some(new) = after.next() {
        loop {
            let Some(old) = before.next() else {
                return false;
            };
            if old == new {
                break;
            }
            if !simplified || old.0 == Token::Eof {
                return false;
            }
        }
        if new.0 == Token::Eof {
            return true;
        }
    }
    false
}
