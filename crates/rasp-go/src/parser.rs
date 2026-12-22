use std::borrow::Cow;
use std::mem;

use crate::ast::{
    ArrayType, AssignStmt, BasicLit, BinaryExpr, Block, BranchStmt, CallExpr, CallStmt, CaseClause,
    ChanDir, ChanType, CommClause, Comment, CommentGroup, CommentId, CompositeLit, Decl, Ellipsis,
    Expr, Field, FieldList, File, ForStmt, FuncDecl, FuncLit, FuncType, GenDecl, Ident, IfStmt,
    ImportSpec, IncDecStmt, IndexExpr, IndexListExpr, InterfaceType, KeyValueExpr, LabeledStmt,
    MapType, ParenExpr, RangeStmt, ReturnStmt, SelectStmt, SelectorExpr, SendStmt, SliceExpr, Spec,
    StarExpr, Stmt, StructType, SwitchStmt, TypeAssertExpr, TypeSpec, TypeSwitchStmt, UnaryExpr,
    ValueSpec,
};
use crate::error::{FormatError, SyntaxError};
use crate::scanner::{Lexeme, ScanError, Scanner};
use crate::source::{Lines, Pos};
use crate::token::{LOWEST_PRECEDENCE, Token};

const MAX_FILE_SIZE: usize = 1 << 29;
const MAX_OPEN_BRACKETS: usize = 5000;

#[derive(Debug)]
pub(crate) enum ParseFailure {
    Error(FormatError),
    TooDeep(SyntaxError),
}

impl From<FormatError> for ParseFailure {
    fn from(error: FormatError) -> Self {
        Self::Error(error)
    }
}

impl From<SyntaxError> for ParseFailure {
    fn from(error: SyntaxError) -> Self {
        Self::Error(FormatError::Syntax(error))
    }
}

type Parse<T> = Result<T, ParseFailure>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum SimpleMode {
    Basic,
    LabelOk,
    RangeOk,
}

enum Simple<'s> {
    Stmt(Stmt<'s>),
    Range {
        lhs: Vec<Expr<'s>>,
        tok_pos: Pos,
        tok: Token,
        range: Pos,
        x: Expr<'s>,
    },
}

struct Param<'s> {
    name: Option<Ident<'s>>,
    typ: Option<Expr<'s>>,
}

enum Split<'s> {
    Name(Ident<'s>, Option<Expr<'s>>),
    Whole(Expr<'s>),
}

struct Parser<'s, 'l> {
    lines: &'l Lines,
    scanner: Scanner<'s>,
    comments: Vec<CommentGroup<'s>>,
    lead_comment: Option<CommentId>,
    line_comment: Option<CommentId>,
    pos: Pos,
    end: Pos,
    tok: Token,
    lit: Cow<'s, str>,
    expr_level: i32,
    in_rhs: bool,
    depth: usize,
    limit: usize,
    brackets: usize,
}

fn at(lines: &Lines, pos: Pos, message: String) -> SyntaxError {
    let position = lines.position(pos);
    SyntaxError {
        line: usize::try_from(position.line).unwrap_or(1).max(1),
        column: usize::try_from(position.column).unwrap_or(1).max(1),
        message,
    }
}

pub(crate) fn parse_file<'s>(src: &'s str, lines: &Lines, limit: usize) -> Parse<File<'s>> {
    if src.len() > MAX_FILE_SIZE {
        return Err(ParseFailure::from(SyntaxError {
            line: 1,
            column: 1,
            message: "the file is too large to parse".to_owned(),
        }));
    }
    let scan_failure = |error: ScanError| at(lines, Pos::from_offset(error.offset), error.message);
    let mut parser = Parser {
        lines,
        scanner: Scanner::new(src).map_err(scan_failure)?,
        comments: Vec::new(),
        lead_comment: None,
        line_comment: None,
        pos: Pos::NONE,
        end: Pos::NONE,
        tok: Token::Illegal,
        lit: Cow::Borrowed(""),
        expr_level: 0,
        in_rhs: false,
        depth: 0,
        limit,
        brackets: 0,
    };
    parser.next()?;
    parser.file()
}

fn pack_index<'s>(x: Expr<'s>, lbrack: Pos, mut args: Vec<Expr<'s>>, rbrack: Pos) -> Expr<'s> {
    if args.len() == 1
        && let Some(index) = args.pop()
    {
        return Expr::Index(Box::new(IndexExpr {
            x,
            lbrack,
            index,
            rbrack,
        }));
    }
    Expr::IndexList(Box::new(IndexListExpr {
        x,
        lbrack,
        indices: args,
        rbrack,
    }))
}

fn split_name(x: Expr<'_>, force: bool) -> Split<'_> {
    match x {
        Expr::Ident(name) => Split::Name(name, None),
        Expr::Binary(binary) if binary.op == Token::Mul => match binary.x {
            Expr::Ident(name) if force || binary.y.is_type_element() => {
                let star = StarExpr {
                    star: binary.op_pos,
                    x: binary.y,
                };
                Split::Name(name, Some(Expr::Star(Box::new(star))))
            }
            _ => Split::Whole(Expr::Binary(binary)),
        },
        Expr::Binary(binary) if binary.op == Token::Or => {
            let force = force || binary.y.is_type_element();
            let BinaryExpr {
                x, op_pos, op, y, ..
            } = *binary;
            let join = |x| Expr::Binary(Box::new(BinaryExpr::new(x, op_pos, op, y)));
            match split_name(x, force) {
                Split::Name(name, Some(lhs)) => Split::Name(name, Some(join(lhs))),
                Split::Name(name, None) => Split::Whole(join(Expr::Ident(name))),
                Split::Whole(x) => Split::Whole(join(x)),
            }
        }
        Expr::Call(mut call) => match call.fun {
            Expr::Ident(name)
                if call.args.len() == 1
                    && !call.ellipsis.is_valid()
                    && (force || call.args[0].is_type_element()) =>
            {
                let paren = ParenExpr {
                    lparen: call.lparen,
                    x: call.args.remove(0),
                    rparen: call.rparen,
                };
                Split::Name(name, Some(Expr::Paren(Box::new(paren))))
            }
            _ => Split::Whole(Expr::Call(call)),
        },
        _ => Split::Whole(x),
    }
}

const fn is_type_switch_assert(x: &Expr<'_>) -> bool {
    matches!(x, Expr::TypeAssert(assert) if assert.typ.is_none())
}

impl<'s> Parser<'s, '_> {
    fn fail<T>(&self, pos: Pos, message: impl Into<String>) -> Parse<T> {
        Err(ParseFailure::from(at(self.lines, pos, message.into())))
    }

    fn found(&self) -> String {
        if self.tok == Token::Semicolon && self.lit == "\n" {
            "newline".to_owned()
        } else if self.tok.is_literal() {
            self.lit.to_string()
        } else {
            format!("'{}'", self.tok.as_str())
        }
    }

    fn fail_expected<T>(&self, pos: Pos, what: &str) -> Parse<T> {
        if pos == self.pos {
            return self.fail(pos, format!("expected {what}, found {}", self.found()));
        }
        self.fail(pos, format!("expected {what}"))
    }

    fn deeper(&mut self) -> Parse<()> {
        self.depth += 1;
        if self.depth > self.limit {
            return Err(ParseFailure::TooDeep(at(
                self.lines,
                self.pos,
                "exceeded max nesting depth".to_owned(),
            )));
        }
        Ok(())
    }

    fn advance(&mut self) -> Parse<()> {
        let Lexeme {
            pos,
            end,
            token,
            text,
        } = self.scanner.scan().map_err(|error| {
            ParseFailure::from(at(
                self.lines,
                Pos::from_offset(error.offset),
                error.message,
            ))
        })?;
        match token {
            Token::LParen | Token::LBrack | Token::LBrace if self.brackets == MAX_OPEN_BRACKETS => {
                return Err(FormatError::TooDeep.into());
            }
            Token::LParen | Token::LBrack | Token::LBrace => self.brackets += 1,
            Token::RParen | Token::RBrack | Token::RBrace => {
                self.brackets = self.brackets.saturating_sub(1);
            }
            _ => {}
        }
        self.pos = pos;
        self.end = end;
        self.tok = token;
        self.lit = text;
        Ok(())
    }

    fn consume_comment_group(&mut self, blank_lines: i32) -> Parse<(CommentId, i32)> {
        let mut list = Vec::new();
        let mut end_line = self.lines.line(self.pos);
        while self.tok == Token::Comment {
            let line = self.lines.line(self.pos);
            if line > end_line + blank_lines {
                break;
            }
            end_line = line;
            if self.lit.as_bytes()[1] == b'*' {
                end_line += memchr::memchr_iter(b'\n', self.lit.as_bytes()).count() as i32;
            }
            list.push(Comment {
                slash: self.pos,
                text: mem::take(&mut self.lit),
            });
            self.advance()?;
        }
        let id = CommentId(self.comments.len() as u32);
        self.comments.push(CommentGroup { list });
        Ok((id, end_line))
    }

    fn next(&mut self) -> Parse<()> {
        self.lead_comment = None;
        self.line_comment = None;
        let previous = self.pos;
        self.advance()?;
        if self.tok != Token::Comment {
            return Ok(());
        }
        let mut comment = None;
        if self.lines.line(self.pos) == self.lines.line(previous) {
            let (id, end_line) = self.consume_comment_group(0)?;
            comment = Some(id);
            if self.lines.line(self.pos) != end_line
                || matches!(self.tok, Token::Semicolon | Token::Eof)
            {
                self.line_comment = comment;
            }
        }
        let mut end_line = -1;
        while self.tok == Token::Comment {
            let (id, line) = self.consume_comment_group(1)?;
            comment = Some(id);
            end_line = line;
        }
        if end_line + 1 == self.lines.line(self.pos) {
            self.lead_comment = comment;
        }
        Ok(())
    }

    fn expect(&mut self, tok: Token) -> Parse<Pos> {
        let pos = self.pos;
        if self.tok != tok {
            return self.fail_expected(pos, &format!("'{}'", tok.as_str()));
        }
        self.next()?;
        Ok(pos)
    }

    fn expect_closing(&mut self, tok: Token, context: &str) -> Parse<Pos> {
        if self.tok != tok && self.tok == Token::Semicolon && self.lit == "\n" {
            return self.fail(self.pos, format!("missing ',' before newline in {context}"));
        }
        self.expect(tok)
    }

    fn expect_semi(&mut self) -> Parse<Option<CommentId>> {
        match self.tok {
            Token::RParen | Token::RBrace => Ok(None),
            Token::Semicolon if self.lit == ";" => {
                self.next()?;
                Ok(self.line_comment)
            }
            Token::Semicolon => {
                let comment = self.line_comment;
                self.next()?;
                Ok(comment)
            }
            _ => self.fail_expected(self.pos, "';'"),
        }
    }

    fn at_comma(&self, context: &str, follow: Token) -> Parse<bool> {
        if self.tok == Token::Comma {
            return Ok(true);
        }
        if self.tok == follow {
            return Ok(false);
        }
        let newline = if self.tok == Token::Semicolon && self.lit == "\n" {
            " before newline"
        } else {
            ""
        };
        self.fail(self.pos, format!("missing ','{newline} in {context}"))
    }

    fn name(&mut self) -> Parse<Ident<'s>> {
        if self.tok != Token::Ident {
            return self.fail_expected(self.pos, "'IDENT'");
        }
        let Cow::Borrowed(name) = self.lit else {
            return self.fail_expected(self.pos, "'IDENT'");
        };
        let ident = Ident {
            pos: self.pos,
            name,
        };
        self.next()?;
        Ok(ident)
    }

    fn ident(&mut self) -> Parse<Expr<'s>> {
        self.name().map(Expr::Ident)
    }

    fn ident_list(&mut self) -> Parse<Vec<Expr<'s>>> {
        let mut list = vec![self.ident()?];
        while self.tok == Token::Comma {
            self.next()?;
            list.push(self.ident()?);
        }
        Ok(list)
    }

    fn expr_list(&mut self, in_rhs: bool) -> Parse<Vec<Expr<'s>>> {
        let old = mem::replace(&mut self.in_rhs, in_rhs);
        let mut list = vec![self.expr()?];
        while self.tok == Token::Comma {
            self.next()?;
            list.push(self.expr()?);
        }
        self.in_rhs = old;
        Ok(list)
    }

    fn typ(&mut self) -> Parse<Expr<'s>> {
        match self.try_type()? {
            Some(typ) => Ok(typ),
            None => self.fail_expected(self.pos, "type"),
        }
    }

    fn qualified_ident(&mut self, ident: Option<Ident<'s>>) -> Parse<Expr<'s>> {
        let typ = self.type_name(ident)?;
        if self.tok == Token::LBrack {
            return self.type_instance(typ);
        }
        Ok(typ)
    }

    fn type_name(&mut self, ident: Option<Ident<'s>>) -> Parse<Expr<'s>> {
        let ident = match ident {
            Some(ident) => ident,
            None => self.name()?,
        };
        if self.tok != Token::Period {
            return Ok(Expr::Ident(ident));
        }
        self.next()?;
        let sel = self.name()?;
        Ok(Expr::Selector(Box::new(SelectorExpr {
            x: Expr::Ident(ident),
            sel,
        })))
    }

    fn array_type(&mut self, lbrack: Pos, mut len: Option<Expr<'s>>) -> Parse<Expr<'s>> {
        if len.is_none() {
            self.expr_level += 1;
            if self.tok == Token::Ellipsis {
                len = Some(Expr::Ellipsis(Box::new(Ellipsis {
                    pos: self.pos,
                    elt: None,
                })));
                self.next()?;
            } else if self.tok != Token::RBrack {
                len = Some(self.rhs()?);
            }
            self.expr_level -= 1;
        }
        if self.tok == Token::Comma {
            return self.fail(self.pos, "unexpected comma; expecting ]");
        }
        let _ = self.expect(Token::RBrack)?;
        let elt = self.typ()?;
        Ok(Expr::Array(Box::new(ArrayType { lbrack, len, elt })))
    }

    fn array_field_or_instance(&mut self, name: Ident<'s>) -> Parse<(Option<Ident<'s>>, Expr<'s>)> {
        let lbrack = self.expect(Token::LBrack)?;
        let mut trailing_comma = Pos::NONE;
        let mut args = Vec::new();
        if self.tok != Token::RBrack {
            self.expr_level += 1;
            args.push(self.rhs()?);
            while self.tok == Token::Comma {
                let comma = self.pos;
                self.next()?;
                if self.tok == Token::RBrack {
                    trailing_comma = comma;
                    break;
                }
                args.push(self.rhs()?);
            }
            self.expr_level -= 1;
        }
        let rbrack = self.expect(Token::RBrack)?;
        if args.is_empty() {
            let elt = self.typ()?;
            let array = ArrayType {
                lbrack,
                len: None,
                elt,
            };
            return Ok((Some(name), Expr::Array(Box::new(array))));
        }
        if args.len() == 1
            && let Some(elt) = self.try_type()?
        {
            if trailing_comma.is_valid() {
                return self.fail(trailing_comma, "unexpected comma; expecting ]");
            }
            let array = ArrayType {
                lbrack,
                len: args.pop(),
                elt,
            };
            return Ok((Some(name), Expr::Array(Box::new(array))));
        }
        Ok((None, pack_index(Expr::Ident(name), lbrack, args, rbrack)))
    }

    fn field_decl(&mut self) -> Parse<Field<'s>> {
        let doc = self.lead_comment;
        let mut names = Vec::new();
        let typ = match self.tok {
            Token::Ident => {
                let name = self.name()?;
                match self.tok {
                    Token::Period => self.qualified_ident(Some(name))?,
                    Token::String | Token::Semicolon | Token::RBrace => Expr::Ident(name),
                    Token::LBrack => {
                        let (name, typ) = self.array_field_or_instance(name)?;
                        names.extend(name.map(Expr::Ident));
                        typ
                    }
                    _ => {
                        names.push(Expr::Ident(name));
                        while self.tok == Token::Comma {
                            self.next()?;
                            names.push(self.ident()?);
                        }
                        self.typ()?
                    }
                }
            }
            Token::Mul => {
                let star = self.pos;
                self.next()?;
                if self.tok == Token::LParen {
                    return self.fail(self.pos, "cannot parenthesize embedded type");
                }
                let x = self.qualified_ident(None)?;
                Expr::Star(Box::new(StarExpr { star, x }))
            }
            Token::LParen => return self.fail(self.pos, "cannot parenthesize embedded type"),
            _ => return self.fail_expected(self.pos, "field name or embedded type"),
        };
        let mut tag = None;
        if self.tok == Token::String {
            tag = Some(Box::new(self.basic_lit()?));
        }
        let comment = self.expect_semi()?;
        Ok(Field {
            doc,
            names,
            typ,
            tag,
            comment,
        })
    }

    fn basic_lit(&mut self) -> Parse<BasicLit<'s>> {
        let lit = BasicLit {
            pos: self.pos,
            end: self.end,
            kind: self.tok,
            value: mem::take(&mut self.lit),
        };
        self.next()?;
        Ok(lit)
    }

    fn struct_type(&mut self) -> Parse<Expr<'s>> {
        let pos = self.expect(Token::Struct)?;
        let opening = self.expect(Token::LBrace)?;
        let mut list = Vec::new();
        while matches!(self.tok, Token::Ident | Token::Mul | Token::LParen) {
            list.push(self.field_decl()?);
        }
        let closing = self.expect(Token::RBrace)?;
        Ok(Expr::Struct(Box::new(StructType {
            pos,
            fields: FieldList {
                opening,
                list,
                closing,
            },
        })))
    }

    fn dots_type(&mut self) -> Parse<Expr<'s>> {
        let pos = self.expect(Token::Ellipsis)?;
        let elt = Some(self.typ()?);
        Ok(Expr::Ellipsis(Box::new(Ellipsis { pos, elt })))
    }

    fn param_decl(&mut self, name: Option<Ident<'s>>, type_sets: bool) -> Parse<Param<'s>> {
        let only_type = |typ| {
            Ok(Param {
                name: None,
                typ: Some(typ),
            })
        };
        if name.is_none() && type_sets && self.tok == Token::Tilde {
            return only_type(self.embedded_elem(None)?);
        }
        let mut param = Param { name, typ: None };
        if param.name.is_some() || self.tok == Token::Ident {
            let name = match param.name {
                Some(name) => name,
                None => self.name()?,
            };
            param.name = Some(name);
            match self.tok {
                Token::Ident
                | Token::Mul
                | Token::Arrow
                | Token::Func
                | Token::Chan
                | Token::Map
                | Token::Struct
                | Token::Interface
                | Token::LParen => param.typ = Some(self.typ()?),
                Token::LBrack => {
                    let (name, typ) = self.array_field_or_instance(name)?;
                    param = Param {
                        name,
                        typ: Some(typ),
                    };
                }
                Token::Ellipsis => {
                    param.typ = Some(self.dots_type()?);
                    return Ok(param);
                }
                Token::Period => return self.param_union(name, type_sets),
                Token::Tilde if type_sets => {
                    param.typ = Some(self.embedded_elem(None)?);
                    return Ok(param);
                }
                Token::Or if type_sets => {
                    return only_type(self.embedded_elem(Some(Expr::Ident(name)))?);
                }
                _ => {}
            }
        } else {
            match self.tok {
                Token::Mul
                | Token::Arrow
                | Token::Func
                | Token::LBrack
                | Token::Chan
                | Token::Map
                | Token::Struct
                | Token::Interface
                | Token::LParen => param.typ = Some(self.typ()?),
                Token::Ellipsis => return only_type(self.dots_type()?),
                _ => return self.fail_expected(self.pos, "')'"),
            }
        }
        if type_sets && self.tok == Token::Or && param.typ.is_some() {
            param.typ = Some(self.embedded_elem(param.typ)?);
        }
        Ok(param)
    }

    fn param_union(&mut self, name: Ident<'s>, type_sets: bool) -> Parse<Param<'s>> {
        let mut typ = self.qualified_ident(Some(name))?;
        if type_sets && self.tok == Token::Or {
            typ = self.embedded_elem(Some(typ))?;
        }
        Ok(Param {
            name: None,
            typ: Some(typ),
        })
    }

    fn parameter_list(
        &mut self,
        first: Option<(Ident<'s>, Option<Expr<'s>>)>,
        closing: Token,
        dots_ok: bool,
    ) -> Parse<Vec<Field<'s>>> {
        let type_params = closing == Token::RBrack;
        let start = first.as_ref().map_or(self.pos, |(name, _)| name.pos);
        let mut list = Vec::new();
        let mut first = first;
        while first.is_some() || self.tok != closing && self.tok != Token::Eof {
            let param = match first.take() {
                Some((name, Some(typ))) => Param {
                    name: Some(name),
                    typ: Some(if type_params {
                        self.embedded_elem(Some(typ))?
                    } else {
                        typ
                    }),
                },
                Some((name, None)) => self.param_decl(Some(name), type_params)?,
                None => self.param_decl(None, type_params)?,
            };
            list.push(param);
            if !self.at_comma("parameter list", closing)? {
                break;
            }
            self.next()?;
        }
        self.check_params(&list, start, type_params)?;
        self.check_dots(&list, dots_ok)?;
        Ok(Self::group_params(list))
    }

    fn check_params(&self, list: &[Param<'s>], start: Pos, type_params: bool) -> Parse<()> {
        let named = list
            .iter()
            .filter(|param| param.name.is_some() && param.typ.is_some())
            .count();
        let typed = list.iter().filter(|param| param.typ.is_some()).count();
        let missing_type = named == typed;
        let missing_name = if list.len() == 1 {
            "missing type parameter name or invalid array length"
        } else {
            "missing type parameter name"
        };
        if list.is_empty() || named == list.len() || named == 0 && !type_params {
            return Ok(());
        }
        let trailing = list.last().filter(|param| param.typ.is_none());
        if missing_type {
            return match trailing {
                Some(_) if type_params => self.fail(self.pos, "missing type constraint"),
                Some(_) => self.fail(self.pos, "missing parameter type"),
                None => Ok(()),
            };
        }
        if named == 0 {
            return self.fail(start, missing_name);
        }
        let unnamed = list
            .iter()
            .filter(|param| param.name.is_none())
            .find_map(|param| param.typ.as_ref());
        let pos = unnamed
            .map(Expr::pos)
            .or_else(|| trailing.and_then(|param| param.name.map(|name| name.pos)));
        match pos {
            Some(pos) if type_params => self.fail(pos, missing_name),
            Some(pos) => self.fail(pos, "missing parameter name"),
            None => Ok(()),
        }
    }

    fn check_dots(&self, list: &[Param<'s>], dots_ok: bool) -> Parse<()> {
        for (index, param) in list.iter().enumerate() {
            let Some(Expr::Ellipsis(dots)) = &param.typ else {
                continue;
            };
            if !dots_ok {
                return self.fail(dots.pos, "invalid use of ...");
            }
            if index + 1 < list.len() {
                return self.fail(dots.pos, "can only use ... with final parameter");
            }
        }
        Ok(())
    }

    fn group_params(list: Vec<Param<'s>>) -> Vec<Field<'s>> {
        let field = |names, typ| Field {
            doc: None,
            names,
            typ,
            tag: None,
            comment: None,
        };
        let has_named = list
            .iter()
            .any(|param| param.name.is_some() && param.typ.is_some());
        let mut fields = Vec::with_capacity(list.len());
        let mut names = Vec::new();
        for param in list {
            match (param.name, param.typ) {
                (Some(name), None) if has_named => names.push(Expr::Ident(name)),
                (Some(name), None) => fields.push(field(Vec::new(), Expr::Ident(name))),
                (name, Some(typ)) => {
                    names.extend(name.map(Expr::Ident));
                    fields.push(field(mem::take(&mut names), typ));
                }
                (None, None) => {}
            }
        }
        fields
    }

    fn type_parameters(&mut self) -> Parse<FieldList<'s>> {
        let opening = self.expect(Token::LBrack)?;
        let mut list = Vec::new();
        if self.tok != Token::RBrack {
            list = self.parameter_list(None, Token::RBrack, false)?;
        }
        let closing = self.expect(Token::RBrack)?;
        if list.is_empty() {
            return self.fail(closing, "empty type parameter list");
        }
        Ok(FieldList {
            opening,
            list,
            closing,
        })
    }

    fn parameters(&mut self, result: bool) -> Parse<FieldList<'s>> {
        let opening = self.expect(Token::LParen)?;
        let mut list = Vec::new();
        if self.tok != Token::RParen {
            list = self.parameter_list(None, Token::RParen, !result)?;
        }
        let closing = self.expect(Token::RParen)?;
        Ok(FieldList {
            opening,
            list,
            closing,
        })
    }

    fn results(&mut self) -> Parse<Option<FieldList<'s>>> {
        if self.tok == Token::LParen {
            return self.parameters(true).map(Some);
        }
        Ok(self.try_type()?.map(|typ| FieldList {
            opening: Pos::NONE,
            list: vec![Field {
                doc: None,
                names: Vec::new(),
                typ,
                tag: None,
                comment: None,
            }],
            closing: Pos::NONE,
        }))
    }

    fn func_type(&mut self) -> Parse<FuncType<'s>> {
        let func = self.expect(Token::Func)?;
        if self.tok == Token::LBrack {
            let params = self.type_parameters()?;
            return self.fail(params.opening, "function type must have no type parameters");
        }
        self.method_type(func)
    }

    fn method_type(&mut self, func: Pos) -> Parse<FuncType<'s>> {
        let params = self.parameters(false)?;
        let results = self.results()?;
        Ok(FuncType {
            func,
            type_params: None,
            params,
            results,
        })
    }

    fn method_spec(&mut self) -> Parse<Field<'s>> {
        let doc = self.lead_comment;
        let mut names = Vec::new();
        let typ = match self.type_name(None)? {
            Expr::Ident(ident) if self.tok == Token::LBrack => {
                let lbrack = self.pos;
                self.next()?;
                self.expr_level += 1;
                let x = self.expr()?;
                self.expr_level -= 1;
                if x.as_ident().is_some() && !matches!(self.tok, Token::Comma | Token::RBrack) {
                    return self.fail(lbrack, "interface method must have no type parameters");
                }
                let mut list = vec![x];
                if self.at_comma("type argument list", Token::RBrack)? {
                    self.next()?;
                    self.type_arguments(&mut list)?;
                }
                let rbrack = self.expect_closing(Token::RBrack, "type argument list")?;
                pack_index(Expr::Ident(ident), lbrack, list, rbrack)
            }
            Expr::Ident(ident) if self.tok == Token::LParen => {
                names.push(Expr::Ident(ident));
                Expr::Func(Box::new(self.method_type(Pos::NONE)?))
            }
            typ if self.tok == Token::LBrack => self.type_instance(typ)?,
            typ => typ,
        };
        Ok(Field {
            doc,
            names,
            typ,
            tag: None,
            comment: None,
        })
    }

    fn embedded_elem(&mut self, x: Option<Expr<'s>>) -> Parse<Expr<'s>> {
        let mut x = match x {
            Some(x) => x,
            None => self.embedded_term()?,
        };
        let outer = self.depth;
        while self.tok == Token::Or {
            self.deeper()?;
            let op_pos = self.pos;
            self.next()?;
            let y = self.embedded_term()?;
            x = Expr::Binary(Box::new(BinaryExpr::new(x, op_pos, Token::Or, y)));
        }
        self.depth = outer;
        Ok(x)
    }

    fn embedded_term(&mut self) -> Parse<Expr<'s>> {
        if self.tok == Token::Tilde {
            let op_pos = self.pos;
            self.next()?;
            let x = self.typ()?;
            return Ok(Expr::Unary(Box::new(UnaryExpr {
                op_pos,
                op: Token::Tilde,
                x,
            })));
        }
        match self.try_type()? {
            Some(typ) => Ok(typ),
            None => self.fail_expected(self.pos, "~ term or type"),
        }
    }

    fn interface_type(&mut self) -> Parse<Expr<'s>> {
        let pos = self.expect(Token::Interface)?;
        let opening = self.expect(Token::LBrace)?;
        let mut list = Vec::new();
        loop {
            let mut field = if self.tok == Token::Ident {
                let mut field = self.method_spec()?;
                if field.names.is_empty() {
                    field.typ = self.embedded_elem(Some(field.typ))?;
                }
                field
            } else {
                let typ = if self.tok == Token::Tilde {
                    self.embedded_elem(None)?
                } else {
                    let Some(typ) = self.try_type()? else {
                        break;
                    };
                    self.embedded_elem(Some(typ))?
                };
                Field {
                    doc: None,
                    names: Vec::new(),
                    typ,
                    tag: None,
                    comment: None,
                }
            };
            field.comment = self.expect_semi()?;
            list.push(field);
        }
        let closing = self.expect(Token::RBrace)?;
        Ok(Expr::Interface(Box::new(InterfaceType {
            pos,
            methods: FieldList {
                opening,
                list,
                closing,
            },
        })))
    }

    fn map_type(&mut self) -> Parse<Expr<'s>> {
        let pos = self.expect(Token::Map)?;
        let _ = self.expect(Token::LBrack)?;
        let key = self.typ()?;
        let _ = self.expect(Token::RBrack)?;
        let value = self.typ()?;
        Ok(Expr::Map(Box::new(MapType { pos, key, value })))
    }

    fn chan_type(&mut self) -> Parse<Expr<'s>> {
        let begin = self.pos;
        let mut dir = ChanDir::Both;
        let mut arrow = Pos::NONE;
        if self.tok == Token::Chan {
            self.next()?;
            if self.tok == Token::Arrow {
                arrow = self.pos;
                self.next()?;
                dir = ChanDir::Send;
            }
        } else {
            arrow = self.expect(Token::Arrow)?;
            let _ = self.expect(Token::Chan)?;
            dir = ChanDir::Recv;
        }
        let value = self.typ()?;
        Ok(Expr::Chan(Box::new(ChanType {
            begin,
            arrow,
            dir,
            value,
        })))
    }

    fn type_arguments(&mut self, list: &mut Vec<Expr<'s>>) -> Parse<()> {
        self.expr_level += 1;
        while !matches!(self.tok, Token::RBrack | Token::Eof) {
            list.push(self.typ()?);
            if !self.at_comma("type argument list", Token::RBrack)? {
                break;
            }
            self.next()?;
        }
        self.expr_level -= 1;
        Ok(())
    }

    fn type_instance(&mut self, typ: Expr<'s>) -> Parse<Expr<'s>> {
        let opening = self.expect(Token::LBrack)?;
        let mut list = Vec::new();
        self.type_arguments(&mut list)?;
        let closing = self.expect_closing(Token::RBrack, "type argument list")?;
        if list.is_empty() {
            return self.fail_expected(closing, "type argument list");
        }
        Ok(pack_index(typ, opening, list, closing))
    }

    fn try_type(&mut self) -> Parse<Option<Expr<'s>>> {
        self.deeper()?;
        let typ = match self.tok {
            Token::Ident => {
                let typ = self.type_name(None)?;
                if self.tok == Token::LBrack {
                    self.type_instance(typ)?
                } else {
                    typ
                }
            }
            Token::LBrack => {
                let lbrack = self.expect(Token::LBrack)?;
                self.array_type(lbrack, None)?
            }
            Token::Struct => self.struct_type()?,
            Token::Mul => {
                let star = self.expect(Token::Mul)?;
                let x = self.typ()?;
                Expr::Star(Box::new(StarExpr { star, x }))
            }
            Token::Func => Expr::Func(Box::new(self.func_type()?)),
            Token::Interface => self.interface_type()?,
            Token::Map => self.map_type()?,
            Token::Chan | Token::Arrow => self.chan_type()?,
            Token::LParen => {
                let lparen = self.pos;
                self.next()?;
                let x = self.typ()?;
                let rparen = self.expect(Token::RParen)?;
                Expr::Paren(Box::new(ParenExpr { lparen, x, rparen }))
            }
            _ => {
                self.depth -= 1;
                return Ok(None);
            }
        };
        self.depth -= 1;
        Ok(Some(typ))
    }

    fn stmt_list(&mut self) -> Parse<Vec<Stmt<'s>>> {
        let mut list = Vec::new();
        while !matches!(
            self.tok,
            Token::Case | Token::Default | Token::RBrace | Token::Eof
        ) {
            list.push(self.stmt()?);
        }
        Ok(list)
    }

    fn block(&mut self) -> Parse<Block<'s>> {
        let lbrace = self.expect(Token::LBrace)?;
        let list = self.stmt_list()?;
        let rbrace = self.expect(Token::RBrace)?;
        Ok(Block {
            lbrace,
            list,
            rbrace,
        })
    }

    fn func_type_or_lit(&mut self) -> Parse<Expr<'s>> {
        let typ = self.func_type()?;
        if self.tok != Token::LBrace {
            return Ok(Expr::Func(Box::new(typ)));
        }
        self.expr_level += 1;
        let body = self.block()?;
        self.expr_level -= 1;
        Ok(Expr::FuncLit(Box::new(FuncLit { typ, body })))
    }

    fn operand(&mut self) -> Parse<Expr<'s>> {
        match self.tok {
            Token::Ident => self.ident(),
            Token::Int | Token::Float | Token::Imag | Token::Char | Token::String => {
                Ok(Expr::BasicLit(Box::new(self.basic_lit()?)))
            }
            Token::LParen => {
                let lparen = self.pos;
                self.next()?;
                self.expr_level += 1;
                let x = self.rhs()?;
                self.expr_level -= 1;
                let rparen = self.expect(Token::RParen)?;
                Ok(Expr::Paren(Box::new(ParenExpr { lparen, x, rparen })))
            }
            Token::Func => self.func_type_or_lit(),
            _ => match self.try_type()? {
                Some(typ) => Ok(typ),
                None => self.fail_expected(self.pos, "operand"),
            },
        }
    }

    fn type_assertion(&mut self, x: Expr<'s>) -> Parse<Expr<'s>> {
        let lparen = self.expect(Token::LParen)?;
        let typ = if self.tok == Token::Type {
            self.next()?;
            None
        } else {
            Some(self.typ()?)
        };
        let rparen = self.expect(Token::RParen)?;
        Ok(Expr::TypeAssert(Box::new(TypeAssertExpr {
            x,
            lparen,
            typ,
            rparen,
        })))
    }

    fn index_or_slice(&mut self, x: Expr<'s>) -> Parse<Expr<'s>> {
        let lbrack = self.expect(Token::LBrack)?;
        if self.tok == Token::RBrack {
            return self.fail_expected(self.pos, "operand");
        }
        self.expr_level += 1;
        let mut low = None;
        if self.tok != Token::Colon {
            low = Some(self.rhs()?);
        }
        if self.tok == Token::Colon {
            return self.slice(x, lbrack, low);
        }
        let mut args: Vec<_> = low.into_iter().collect();
        while self.tok == Token::Comma {
            self.next()?;
            if !matches!(self.tok, Token::RBrack | Token::Eof) {
                args.push(self.typ()?);
            }
        }
        self.expr_level -= 1;
        let rbrack = self.expect(Token::RBrack)?;
        Ok(pack_index(x, lbrack, args, rbrack))
    }

    fn slice(&mut self, x: Expr<'s>, lbrack: Pos, low: Option<Expr<'s>>) -> Parse<Expr<'s>> {
        let mut colons = [Pos::NONE; 2];
        let mut bounds = [None, None];
        let mut count = 0;
        while self.tok == Token::Colon && count < 2 {
            colons[count] = self.pos;
            self.next()?;
            if !matches!(self.tok, Token::Colon | Token::RBrack | Token::Eof) {
                bounds[count] = Some(self.rhs()?);
            }
            count += 1;
        }
        self.expr_level -= 1;
        let rbrack = self.expect(Token::RBrack)?;
        let [high, max] = bounds;
        if count == 2 && high.is_none() {
            return self.fail(colons[0], "middle index required in 3-index slice");
        }
        if count == 2 && max.is_none() {
            return self.fail(colons[1], "final index required in 3-index slice");
        }
        Ok(Expr::Slice(Box::new(SliceExpr {
            x,
            lbrack,
            low,
            high,
            max,
            rbrack,
        })))
    }

    fn call(&mut self, fun: Expr<'s>) -> Parse<Expr<'s>> {
        let lparen = self.expect(Token::LParen)?;
        self.expr_level += 1;
        let mut args = Vec::new();
        let mut ellipsis = Pos::NONE;
        while !matches!(self.tok, Token::RParen | Token::Eof) && !ellipsis.is_valid() {
            args.push(self.rhs()?);
            if self.tok == Token::Ellipsis {
                ellipsis = self.pos;
                self.next()?;
            }
            if !self.at_comma("argument list", Token::RParen)? {
                break;
            }
            self.next()?;
        }
        self.expr_level -= 1;
        let rparen = self.expect_closing(Token::RParen, "argument list")?;
        Ok(Expr::Call(Box::new(CallExpr {
            fun,
            lparen,
            args,
            ellipsis,
            rparen,
        })))
    }

    fn element_value(&mut self) -> Parse<Expr<'s>> {
        if self.tok == Token::LBrace {
            return self.literal_value(None);
        }
        self.expr()
    }

    fn element(&mut self) -> Parse<Expr<'s>> {
        let key = self.element_value()?;
        if self.tok != Token::Colon {
            return Ok(key);
        }
        let colon = self.pos;
        self.next()?;
        let value = self.element_value()?;
        Ok(Expr::KeyValue(Box::new(KeyValueExpr { key, colon, value })))
    }

    fn literal_value(&mut self, typ: Option<Expr<'s>>) -> Parse<Expr<'s>> {
        self.deeper()?;
        let lbrace = self.expect(Token::LBrace)?;
        let mut elts = Vec::new();
        self.expr_level += 1;
        while !matches!(self.tok, Token::RBrace | Token::Eof) {
            elts.push(self.element()?);
            if !self.at_comma("composite literal", Token::RBrace)? {
                break;
            }
            self.next()?;
        }
        self.expr_level -= 1;
        let rbrace = self.expect_closing(Token::RBrace, "composite literal")?;
        self.depth -= 1;
        Ok(Expr::CompositeLit(Box::new(CompositeLit {
            typ,
            lbrace,
            elts,
            rbrace,
        })))
    }

    fn primary_expr(&mut self, x: Option<Expr<'s>>) -> Parse<Expr<'s>> {
        let mut x = match x {
            Some(x) => x,
            None => self.operand()?,
        };
        let outer = self.depth;
        loop {
            self.deeper()?;
            x = match self.tok {
                Token::Period => {
                    self.next()?;
                    match self.tok {
                        Token::Ident => {
                            let sel = self.name()?;
                            Expr::Selector(Box::new(SelectorExpr { x, sel }))
                        }
                        Token::LParen => self.type_assertion(x)?,
                        _ => return self.fail_expected(self.pos, "selector or type assertion"),
                    }
                }
                Token::LBrack => self.index_or_slice(x)?,
                Token::LParen => self.call(x)?,
                Token::LBrace if self.starts_literal(&x) => {
                    if matches!(x, Expr::Paren(_)) {
                        return self.fail(
                            x.unparen().pos(),
                            "cannot parenthesize type in composite literal",
                        );
                    }
                    self.literal_value(Some(x))?
                }
                _ => {
                    self.depth = outer;
                    return Ok(x);
                }
            };
        }
    }

    fn starts_literal(&self, x: &Expr<'s>) -> bool {
        match x.unparen() {
            Expr::Ident(_) | Expr::Selector(_) | Expr::Index(_) | Expr::IndexList(_) => {
                self.expr_level >= 0
            }
            Expr::Array(_) | Expr::Struct(_) | Expr::Map(_) => true,
            _ => false,
        }
    }

    fn unary_expr(&mut self) -> Parse<Expr<'s>> {
        self.deeper()?;
        let pos = self.pos;
        let op = self.tok;
        let x = match op {
            Token::Add | Token::Sub | Token::Not | Token::Xor | Token::And | Token::Tilde => {
                self.next()?;
                let x = self.unary_expr()?;
                Expr::Unary(Box::new(UnaryExpr { op_pos: pos, op, x }))
            }
            Token::Arrow => {
                self.next()?;
                match self.unary_expr()? {
                    Expr::Chan(mut chan) => {
                        self.reassociate(&mut chan, pos)?;
                        Expr::Chan(chan)
                    }
                    x => Expr::Unary(Box::new(UnaryExpr { op_pos: pos, op, x })),
                }
            }
            Token::Mul => {
                self.next()?;
                let x = self.unary_expr()?;
                Expr::Star(Box::new(StarExpr { star: pos, x }))
            }
            _ => self.primary_expr(None)?,
        };
        self.depth -= 1;
        Ok(x)
    }

    fn reassociate(&self, chan: &mut ChanType<'s>, arrow: Pos) -> Parse<()> {
        let mut arrow = arrow;
        let mut chan = chan;
        loop {
            if chan.dir == ChanDir::Recv {
                return self.fail_expected(chan.arrow, "'chan'");
            }
            let old_arrow = chan.arrow;
            chan.begin = arrow;
            chan.arrow = arrow;
            arrow = old_arrow;
            if mem::replace(&mut chan.dir, ChanDir::Recv) != ChanDir::Send {
                return Ok(());
            }
            let Expr::Chan(inner) = &mut chan.value else {
                return self.fail_expected(arrow, "channel type");
            };
            chan = inner;
        }
    }

    fn operator(&self) -> Token {
        if self.in_rhs && self.tok == Token::Assign {
            return Token::Eql;
        }
        self.tok
    }

    fn binary_expr(&mut self, x: Option<Expr<'s>>, lowest: u8) -> Parse<Expr<'s>> {
        let mut x = match x {
            Some(x) => x,
            None => self.unary_expr()?,
        };
        let outer = self.depth;
        loop {
            self.deeper()?;
            let op = self.operator();
            let precedence = op.precedence();
            if precedence < lowest {
                self.depth = outer;
                return Ok(x);
            }
            let op_pos = self.expect(op)?;
            let y = self.binary_expr(None, precedence + 1)?;
            x = Expr::Binary(Box::new(BinaryExpr::new(x, op_pos, op, y)));
        }
    }

    fn expr(&mut self) -> Parse<Expr<'s>> {
        self.binary_expr(None, LOWEST_PRECEDENCE + 1)
    }

    fn rhs(&mut self) -> Parse<Expr<'s>> {
        let old = mem::replace(&mut self.in_rhs, true);
        let x = self.expr()?;
        self.in_rhs = old;
        Ok(x)
    }

    fn simple_stmt(&mut self, mode: SimpleMode) -> Parse<Simple<'s>> {
        let mut x = self.expr_list(false)?;
        let tok_pos = self.pos;
        let tok = self.tok;
        if matches!(
            tok,
            Token::Define
                | Token::Assign
                | Token::AddAssign
                | Token::SubAssign
                | Token::MulAssign
                | Token::QuoAssign
                | Token::RemAssign
                | Token::AndAssign
                | Token::OrAssign
                | Token::XorAssign
                | Token::ShlAssign
                | Token::ShrAssign
                | Token::AndNotAssign
        ) {
            self.next()?;
            if mode == SimpleMode::RangeOk
                && self.tok == Token::Range
                && matches!(tok, Token::Define | Token::Assign)
            {
                let range = self.pos;
                self.next()?;
                let y = self.rhs()?;
                return Ok(Simple::Range {
                    lhs: x,
                    tok_pos,
                    tok,
                    range,
                    x: y,
                });
            }
            let rhs = self.expr_list(true)?;
            return Ok(Simple::Stmt(Stmt::Assign(Box::new(AssignStmt {
                lhs: x,
                tok_pos,
                tok,
                rhs,
            }))));
        }
        if x.len() > 1 {
            return self.fail_expected(x[0].pos(), "1 expression");
        }
        let x = x.remove(0);
        Ok(Simple::Stmt(match tok {
            Token::Colon => {
                self.next()?;
                if mode != SimpleMode::LabelOk || x.as_ident().is_none() {
                    return self.fail(tok_pos, "illegal label declaration");
                }
                let stmt = self.stmt()?;
                Stmt::Labeled(Box::new(LabeledStmt {
                    label: x,
                    colon: tok_pos,
                    stmt,
                }))
            }
            Token::Arrow => {
                self.next()?;
                let value = self.rhs()?;
                Stmt::Send(Box::new(SendStmt {
                    chan: x,
                    arrow: tok_pos,
                    value,
                }))
            }
            Token::Inc | Token::Dec => {
                self.next()?;
                Stmt::IncDec(Box::new(IncDecStmt { x, tok_pos, tok }))
            }
            _ => Stmt::Expr(Box::new(x)),
        }))
    }

    fn basic_stmt(&mut self) -> Parse<Stmt<'s>> {
        match self.simple_stmt(SimpleMode::Basic)? {
            Simple::Stmt(stmt) => Ok(stmt),
            Simple::Range { range, .. } => self.fail_expected(range, "operand"),
        }
    }

    fn call_stmt(&mut self, tok: Token) -> Parse<CallStmt<'s>> {
        let pos = self.expect(tok)?;
        let call = self.rhs()?;
        let keyword = tok.as_str();
        if matches!(call, Expr::Paren(_)) {
            return self.fail(
                call.pos(),
                format!("expression in {keyword} must not be parenthesized"),
            );
        }
        if !matches!(call, Expr::Call(_)) {
            return self.fail(
                call.end(),
                format!("expression in {keyword} must be function call"),
            );
        }
        let _ = self.expect_semi()?;
        Ok(CallStmt { pos, call })
    }

    fn return_stmt(&mut self) -> Parse<Stmt<'s>> {
        let pos = self.expect(Token::Return)?;
        let mut results = Vec::new();
        if !matches!(self.tok, Token::Semicolon | Token::RBrace) {
            results = self.expr_list(true)?;
        }
        let _ = self.expect_semi()?;
        Ok(Stmt::Return(Box::new(ReturnStmt { pos, results })))
    }

    fn branch_stmt(&mut self, tok: Token) -> Parse<Stmt<'s>> {
        let pos = self.expect(tok)?;
        let mut label = None;
        if tok == Token::Goto
            || matches!(tok, Token::Continue | Token::Break) && self.tok == Token::Ident
        {
            label = Some(self.ident()?);
        }
        let _ = self.expect_semi()?;
        Ok(Stmt::Branch(Box::new(BranchStmt { pos, tok, label })))
    }

    fn condition(&self, stmt: Stmt<'s>, want: &str) -> Parse<Expr<'s>> {
        let found = match stmt {
            Stmt::Expr(x) => return Ok(*x),
            Stmt::Assign(_) => "assignment",
            _ => "simple statement",
        };
        self.fail(
            stmt.pos(),
            format!(
                "expected {want}, found {found} (missing parentheses around composite literal?)"
            ),
        )
    }

    fn if_header(&mut self) -> Parse<(Option<Stmt<'s>>, Expr<'s>)> {
        if self.tok == Token::LBrace {
            return self.fail(self.pos, "missing condition in if statement");
        }
        let level = mem::replace(&mut self.expr_level, -1);
        let mut init = None;
        if self.tok != Token::Semicolon {
            if self.tok == Token::Var {
                self.next()?;
                return self.fail(self.pos, "var declaration not allowed in if initializer");
            }
            init = Some(self.basic_stmt()?);
        }
        let mut cond = None;
        let mut semicolon = None;
        if self.tok == Token::LBrace {
            cond = init.take();
        } else {
            if self.tok == Token::Semicolon {
                semicolon = Some((self.pos, self.lit == "\n"));
            }
            let _ = self.expect(Token::Semicolon)?;
            if self.tok != Token::LBrace {
                cond = Some(self.basic_stmt()?);
            }
        }
        self.expr_level = level;
        match (cond, semicolon) {
            (Some(cond), _) => Ok((init, self.condition(cond, "boolean expression")?)),
            (None, Some((pos, true))) => {
                self.fail(pos, "unexpected newline, expecting { after if clause")
            }
            (None, Some((pos, false))) => self.fail(pos, "missing condition in if statement"),
            (None, None) => self.fail(self.pos, "missing condition in if statement"),
        }
    }

    fn if_stmt(&mut self) -> Parse<Stmt<'s>> {
        self.deeper()?;
        let pos = self.expect(Token::If)?;
        let (init, cond) = self.if_header()?;
        let body = self.block()?;
        let mut otherwise = None;
        if self.tok == Token::Else {
            self.next()?;
            otherwise = Some(match self.tok {
                Token::If => self.if_stmt()?,
                Token::LBrace => {
                    let block = self.block()?;
                    let _ = self.expect_semi()?;
                    Stmt::Block(Box::new(block))
                }
                _ => return self.fail_expected(self.pos, "if statement or block"),
            });
        } else {
            let _ = self.expect_semi()?;
        }
        self.depth -= 1;
        Ok(Stmt::If(Box::new(IfStmt {
            pos,
            init,
            cond,
            body,
            otherwise,
        })))
    }

    fn case_clause(&mut self) -> Parse<Stmt<'s>> {
        let pos = self.pos;
        let mut list = Vec::new();
        if self.tok == Token::Case {
            self.next()?;
            list = self.expr_list(true)?;
        } else {
            let _ = self.expect(Token::Default)?;
        }
        let colon = self.expect(Token::Colon)?;
        let body = self.stmt_list()?;
        Ok(Stmt::Case(Box::new(CaseClause {
            pos,
            list,
            colon,
            body,
        })))
    }

    fn is_type_switch_guard(&self, stmt: &Stmt<'s>) -> Parse<bool> {
        match stmt {
            Stmt::Expr(x) => Ok(is_type_switch_assert(x)),
            Stmt::Assign(assign)
                if assign.lhs.len() == 1
                    && assign.rhs.len() == 1
                    && is_type_switch_assert(&assign.rhs[0]) =>
            {
                if assign.tok == Token::Assign {
                    return self.fail(assign.tok_pos, "expected ':=', found '='");
                }
                Ok(assign.tok == Token::Define)
            }
            _ => Ok(false),
        }
    }

    fn clauses(&mut self, clause: impl Fn(&mut Self) -> Parse<Stmt<'s>>) -> Parse<Block<'s>> {
        let lbrace = self.expect(Token::LBrace)?;
        let mut list = Vec::new();
        while matches!(self.tok, Token::Case | Token::Default) {
            list.push(clause(self)?);
        }
        let rbrace = self.expect(Token::RBrace)?;
        let _ = self.expect_semi()?;
        Ok(Block {
            lbrace,
            list,
            rbrace,
        })
    }

    fn switch_stmt(&mut self) -> Parse<Stmt<'s>> {
        let pos = self.expect(Token::Switch)?;
        let mut init = None;
        let mut tag = None;
        if self.tok != Token::LBrace {
            let level = mem::replace(&mut self.expr_level, -1);
            if self.tok != Token::Semicolon {
                tag = Some(self.basic_stmt()?);
            }
            if self.tok == Token::Semicolon {
                self.next()?;
                init = tag.take();
                if self.tok != Token::LBrace {
                    tag = Some(self.basic_stmt()?);
                }
            }
            self.expr_level = level;
        }
        let guard = match &tag {
            Some(stmt) => self.is_type_switch_guard(stmt)?,
            None => false,
        };
        let body = self.clauses(Self::case_clause)?;
        Ok(match tag {
            Some(assign) if guard => Stmt::TypeSwitch(Box::new(TypeSwitchStmt {
                pos,
                init,
                assign,
                body,
            })),
            tag => {
                let tag = match tag {
                    Some(stmt) => Some(self.condition(stmt, "switch expression")?),
                    None => None,
                };
                Stmt::Switch(Box::new(SwitchStmt {
                    pos,
                    init,
                    tag,
                    body,
                }))
            }
        })
    }

    fn comm_clause(&mut self) -> Parse<Stmt<'s>> {
        let pos = self.pos;
        let mut comm = None;
        if self.tok == Token::Case {
            self.next()?;
            let mut lhs = self.expr_list(false)?;
            let tok_pos = self.pos;
            let tok = self.tok;
            if matches!(tok, Token::Assign | Token::Define) {
                if lhs.len() > 2 {
                    return self.fail_expected(lhs[0].pos(), "1 or 2 expressions");
                }
                self.next()?;
                let rhs = vec![self.rhs()?];
                comm = Some(Stmt::Assign(Box::new(AssignStmt {
                    lhs,
                    tok_pos,
                    tok,
                    rhs,
                })));
            } else {
                if lhs.len() > 1 {
                    return self.fail_expected(lhs[0].pos(), "1 expression");
                }
                let x = lhs.remove(0);
                comm = Some(if tok == Token::Arrow {
                    self.next()?;
                    let value = self.rhs()?;
                    Stmt::Send(Box::new(SendStmt {
                        chan: x,
                        arrow: tok_pos,
                        value,
                    }))
                } else {
                    Stmt::Expr(Box::new(x))
                });
            }
        } else {
            let _ = self.expect(Token::Default)?;
        }
        let colon = self.expect(Token::Colon)?;
        let body = self.stmt_list()?;
        Ok(Stmt::Comm(Box::new(CommClause {
            pos,
            comm,
            colon,
            body,
        })))
    }

    fn select_stmt(&mut self) -> Parse<Stmt<'s>> {
        let pos = self.expect(Token::Select)?;
        let body = self.clauses(Self::comm_clause)?;
        Ok(Stmt::Select(Box::new(SelectStmt { pos, body })))
    }

    fn for_stmt(&mut self) -> Parse<Stmt<'s>> {
        let pos = self.expect(Token::For)?;
        let mut init = None;
        let mut cond = None;
        let mut post = None;
        let mut range = None;
        if self.tok != Token::LBrace {
            let level = mem::replace(&mut self.expr_level, -1);
            if self.tok == Token::Range {
                self.next()?;
                range = Some((Vec::new(), Pos::NONE, Token::Illegal, self.rhs()?));
            } else if self.tok != Token::Semicolon {
                match self.simple_stmt(SimpleMode::RangeOk)? {
                    Simple::Stmt(stmt) => cond = Some(stmt),
                    Simple::Range {
                        lhs,
                        tok_pos,
                        tok,
                        x,
                        ..
                    } => range = Some((lhs, tok_pos, tok, x)),
                }
            }
            if range.is_none() && self.tok == Token::Semicolon {
                self.next()?;
                init = cond.take();
                if self.tok != Token::Semicolon {
                    cond = Some(self.basic_stmt()?);
                }
                let _ = self.expect_semi()?;
                if self.tok != Token::LBrace {
                    post = Some(self.basic_stmt()?);
                }
            }
            self.expr_level = level;
        }
        let body = self.block()?;
        let _ = self.expect_semi()?;
        if let Some((lhs, tok_pos, tok, x)) = range {
            if let Some(extra) = lhs.last().filter(|_| lhs.len() > 2) {
                return self.fail_expected(extra.pos(), "at most 2 expressions");
            }
            let mut lhs = lhs.into_iter();
            return Ok(Stmt::Range(Box::new(RangeStmt {
                pos,
                key: lhs.next(),
                value: lhs.next(),
                tok_pos,
                tok,
                x,
                body,
            })));
        }
        let cond = match cond {
            Some(stmt) => Some(self.condition(stmt, "boolean or range expression")?),
            None => None,
        };
        Ok(Stmt::For(Box::new(ForStmt {
            pos,
            init,
            cond,
            post,
            body,
        })))
    }

    fn stmt(&mut self) -> Parse<Stmt<'s>> {
        self.deeper()?;
        let stmt = match self.tok {
            Token::Const | Token::Type | Token::Var => {
                Stmt::Decl(Box::new(self.gen_decl(self.tok)?))
            }
            Token::Ident
            | Token::Int
            | Token::Float
            | Token::Imag
            | Token::Char
            | Token::String
            | Token::Func
            | Token::LParen
            | Token::LBrack
            | Token::Struct
            | Token::Map
            | Token::Chan
            | Token::Interface
            | Token::Add
            | Token::Sub
            | Token::Mul
            | Token::And
            | Token::Xor
            | Token::Arrow
            | Token::Not => match self.simple_stmt(SimpleMode::LabelOk)? {
                Simple::Stmt(labeled @ Stmt::Labeled(_)) => labeled,
                Simple::Stmt(stmt) => {
                    let _ = self.expect_semi()?;
                    stmt
                }
                Simple::Range { range, .. } => return self.fail_expected(range, "operand"),
            },
            Token::Go => Stmt::Go(Box::new(self.call_stmt(Token::Go)?)),
            Token::Defer => Stmt::Defer(Box::new(self.call_stmt(Token::Defer)?)),
            Token::Return => self.return_stmt()?,
            Token::Break | Token::Continue | Token::Goto | Token::Fallthrough => {
                self.branch_stmt(self.tok)?
            }
            Token::LBrace => {
                let block = self.block()?;
                let _ = self.expect_semi()?;
                Stmt::Block(Box::new(block))
            }
            Token::If => self.if_stmt()?,
            Token::Switch => self.switch_stmt()?,
            Token::Select => self.select_stmt()?,
            Token::For => self.for_stmt()?,
            Token::Semicolon => {
                let semicolon = self.pos;
                self.next()?;
                Stmt::Empty { semicolon }
            }
            Token::RBrace => Stmt::Empty {
                semicolon: self.pos,
            },
            _ => return self.fail_expected(self.pos, "statement"),
        };
        self.depth -= 1;
        Ok(stmt)
    }

    fn import_spec(&mut self, doc: Option<CommentId>) -> Parse<Spec<'s>> {
        let mut name = None;
        if self.tok == Token::Ident {
            name = Some(self.ident()?);
        } else if self.tok == Token::Period {
            name = Some(Expr::Ident(Ident {
                pos: self.pos,
                name: ".",
            }));
            self.next()?;
        }
        if self.tok != Token::String {
            let message = if self.tok.is_literal() {
                "import path must be a string"
            } else {
                "missing import path"
            };
            return self.fail(self.pos, message);
        }
        let path = self.basic_lit()?;
        let comment = self.expect_semi()?;
        Ok(Spec::Import(Box::new(ImportSpec {
            doc,
            name,
            path,
            comment,
            end_pos: Pos::NONE,
        })))
    }

    fn value_spec(&mut self, doc: Option<CommentId>, keyword: Token) -> Parse<Spec<'s>> {
        let names = self.ident_list()?;
        let mut typ = None;
        let mut values = Vec::new();
        if keyword == Token::Var {
            if self.tok != Token::Assign {
                typ = Some(self.typ()?);
            }
        } else if !matches!(self.tok, Token::Eof | Token::Semicolon | Token::RParen) {
            typ = self.try_type()?;
        }
        if self.tok == Token::Assign {
            self.next()?;
            values = self.expr_list(true)?;
        }
        let comment = self.expect_semi()?;
        Ok(Spec::Value(Box::new(ValueSpec {
            doc,
            names,
            typ,
            values,
            comment,
        })))
    }

    fn type_spec(&mut self, doc: Option<CommentId>) -> Parse<Spec<'s>> {
        let name = self.ident()?;
        let mut type_params = None;
        let mut assign = Pos::NONE;
        let mut array = None;
        if self.tok == Token::LBrack {
            let lbrack = self.pos;
            self.next()?;
            if self.tok == Token::Ident {
                let mut x = self.ident()?;
                if self.tok != Token::LBrack {
                    self.expr_level += 1;
                    let lhs = self.primary_expr(Some(x))?;
                    x = self.binary_expr(Some(lhs), LOWEST_PRECEDENCE + 1)?;
                    self.expr_level -= 1;
                }
                match split_name(x, self.tok == Token::Comma) {
                    Split::Name(name, typ) if typ.is_some() || self.tok != Token::RBrack => {
                        let list = self.parameter_list(Some((name, typ)), Token::RBrack, false)?;
                        let closing = self.expect(Token::RBrack)?;
                        type_params = Some(FieldList {
                            opening: lbrack,
                            list,
                            closing,
                        });
                    }
                    Split::Name(name, _) => {
                        array = Some(self.array_type(lbrack, Some(Expr::Ident(name)))?);
                    }
                    Split::Whole(x) => array = Some(self.array_type(lbrack, Some(x))?),
                }
            } else {
                array = Some(self.array_type(lbrack, None)?);
            }
        }
        let typ = match array {
            Some(array) => array,
            None => {
                if self.tok == Token::Assign {
                    assign = self.pos;
                    self.next()?;
                }
                self.typ()?
            }
        };
        let comment = self.expect_semi()?;
        Ok(Spec::Type(Box::new(TypeSpec {
            doc,
            name,
            type_params,
            assign,
            typ,
            comment,
        })))
    }

    fn spec(&mut self, doc: Option<CommentId>, keyword: Token) -> Parse<Spec<'s>> {
        match keyword {
            Token::Import => self.import_spec(doc),
            Token::Type => self.type_spec(doc),
            _ => self.value_spec(doc, keyword),
        }
    }

    fn gen_decl(&mut self, keyword: Token) -> Parse<GenDecl<'s>> {
        let doc = self.lead_comment;
        let pos = self.expect(keyword)?;
        let mut lparen = Pos::NONE;
        let mut rparen = Pos::NONE;
        let mut specs = Vec::new();
        if self.tok == Token::LParen {
            lparen = self.pos;
            self.next()?;
            while !matches!(self.tok, Token::RParen | Token::Eof) {
                specs.push(self.spec(self.lead_comment, keyword)?);
            }
            rparen = self.expect(Token::RParen)?;
            let _ = self.expect_semi()?;
        } else {
            specs.push(self.spec(None, keyword)?);
        }
        Ok(GenDecl {
            doc,
            pos,
            tok: keyword,
            lparen,
            specs,
            rparen,
        })
    }

    fn func_decl(&mut self) -> Parse<FuncDecl<'s>> {
        let doc = self.lead_comment;
        let func = self.expect(Token::Func)?;
        let mut recv = None;
        if self.tok == Token::LParen {
            recv = Some(self.parameters(false)?);
        }
        let name = self.ident()?;
        let mut type_params = None;
        if self.tok == Token::LBrack {
            type_params = Some(self.type_parameters()?);
        }
        let mut typ = self.method_type(func)?;
        typ.type_params = type_params;
        let mut body = None;
        if self.tok == Token::LBrace {
            body = Some(self.block()?);
            let _ = self.expect_semi()?;
        } else if self.tok == Token::Semicolon {
            self.next()?;
            if self.tok == Token::LBrace {
                return self.fail(self.pos, "unexpected semicolon or newline before {");
            }
        } else {
            let _ = self.expect_semi()?;
        }
        Ok(FuncDecl {
            doc,
            recv,
            name,
            typ,
            body,
        })
    }

    fn file(&mut self) -> Parse<File<'s>> {
        let doc = self.lead_comment;
        let package = self.expect(Token::Package)?;
        let name = self.ident()?;
        let _ = self.expect_semi()?;
        let mut decls = Vec::new();
        let mut imports_done = false;
        while self.tok != Token::Eof {
            decls.push(match self.tok {
                Token::Import if imports_done => {
                    return self.fail(self.pos, "imports must appear before other declarations");
                }
                Token::Import => Decl::Gen(Box::new(self.gen_decl(Token::Import)?)),
                Token::Const | Token::Var | Token::Type => {
                    imports_done = true;
                    Decl::Gen(Box::new(self.gen_decl(self.tok)?))
                }
                Token::Func => {
                    imports_done = true;
                    Decl::Func(Box::new(self.func_decl()?))
                }
                _ => return self.fail_expected(self.pos, "declaration"),
            });
        }
        let comments = mem::take(&mut self.comments);
        let order = (0..comments.len() as u32).map(CommentId).collect();
        Ok(File {
            doc,
            package,
            name,
            decls,
            comments,
            order,
        })
    }
}
