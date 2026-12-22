use std::borrow::Cow;
use std::cell::Cell;
use std::mem;

use bumpalo::Bump;

use crate::ast::{
    ArrayType, AssignStmt, BasicLit, BinaryExpr, Block, BranchStmt, CallExpr, CallStmt, CaseClause,
    ChanDir, ChanType, CommClause, Comment, CommentGroup, CommentId, Comments, CompositeLit, Decl,
    Ellipsis, Expr, Field, FieldList, File, ForStmt, FuncDecl, FuncLit, FuncType, GenDecl, Ident,
    IfStmt, ImportSpec, IncDecStmt, IndexExpr, IndexListExpr, InterfaceType, KeyValueExpr,
    LabeledStmt, MapType, ParenExpr, RangeStmt, ReturnStmt, SelectStmt, SelectorExpr, SendStmt,
    SliceExpr, Spec, StarExpr, Stmt, StructType, SwitchStmt, TypeAssertExpr, TypeSpec,
    TypeSwitchStmt, UnaryExpr, ValueSpec,
};
use crate::error::{FormatError, SyntaxError};
use crate::scanner::{ScanError, Scanner};
use crate::source::{Lines, MergedLines, Pos};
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

#[derive(Debug)]
struct Stopped;

type Parse<T> = Result<T, Stopped>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum SimpleMode {
    Basic,
    LabelOk,
    RangeOk,
}

enum Simple<'s> {
    Stmt(Stmt<'s>),
    Range {
        lhs: &'s mut [Expr<'s>],
        tok_pos: Pos,
        tok: Token,
        range: Pos,
        x: Expr<'s>,
    },
}

struct Param<'s> {
    name: Option<&'s Ident<'s>>,
    typ: Option<Expr<'s>>,
}

enum Split<'s> {
    Name(&'s Ident<'s>, Option<Expr<'s>>),
    Whole(Expr<'s>),
}

pub(crate) struct Parser<'t, 's> {
    texts: &'t Bump,
    arena: &'s Bump,
    src: &'t str,
    scanner: Scanner<'t>,
    failure: Option<ParseFailure>,
    comments: Comments<'t>,
    group: Vec<Comment<'t>>,
    lead_comment: Option<CommentId>,
    line_comment: Option<CommentId>,
    pos: Pos,
    line: u32,
    tok: Token,
    expr_level: i32,
    in_rhs: bool,
    depth: usize,
    limit: usize,
    brackets: usize,
    imports_done: bool,
    exprs: Vec<Expr<'s>>,
    stmts: Vec<Stmt<'s>>,
    fields: Vec<Field<'s>>,
    params: Vec<Param<'s>>,
    specs: Vec<Spec<'s>>,
}

fn emptied<A, B>(list: Vec<A>) -> Vec<B> {
    list.into_iter().filter_map(|_| None).collect()
}

#[cold]
fn at(src: &str, pos: Pos, message: String) -> SyntaxError {
    let mut lines = Lines::new(src);
    for newline in memchr::memchr_iter(b'\n', src.as_bytes()) {
        lines.start_at(newline + 1);
    }
    let position = lines.position(pos);
    SyntaxError {
        line: usize::try_from(position.line).unwrap_or(1).max(1),
        column: usize::try_from(position.column).unwrap_or(1).max(1),
        message,
    }
}

fn scan_failure(src: &str, error: ScanError) -> ParseFailure {
    at(src, Pos::from_offset(error.offset), error.message).into()
}

type Failed<T> = Result<T, ParseFailure>;

pub(crate) struct Parsed<'s> {
    pub(crate) file: File<'s>,
    pub(crate) comments: Comments<'s>,
    pub(crate) lines: Lines,
}

pub(crate) fn parse_file<'s>(arena: &'s Bump, src: &'s str, limit: usize) -> Failed<Parsed<'s>> {
    let mut parser = Parser::new(arena, arena, src, limit)?;
    let mut file = parser.header()?;
    while let Some(decl) = parser.next_decl()? {
        file.decls.push(decl);
    }
    Ok(Parsed {
        file,
        comments: parser.comments,
        lines: parser.scanner.into_lines(),
    })
}

const fn is_type_switch_assert(x: &Expr<'_>) -> bool {
    matches!(x, Expr::TypeAssert(assert) if assert.typ.is_none())
}

impl<'t: 's, 's> Parser<'t, 's> {
    pub(crate) fn new(
        texts: &'t Bump,
        arena: &'s Bump,
        src: &'t str,
        limit: usize,
    ) -> Failed<Self> {
        if src.len() > MAX_FILE_SIZE {
            return Err(ParseFailure::from(SyntaxError {
                line: 1,
                column: 1,
                message: "the file is too large to parse".to_owned(),
            }));
        }
        let mut parser = Self {
            texts,
            arena,
            src,
            scanner: Scanner::new(src).map_err(|error| scan_failure(src, *error))?,
            failure: None,
            comments: Comments::default(),
            group: Vec::new(),
            lead_comment: None,
            line_comment: None,
            pos: Pos::NONE,
            line: 0,
            tok: Token::Illegal,
            expr_level: 0,
            in_rhs: false,
            depth: 0,
            limit,
            brackets: 0,
            imports_done: false,
            exprs: Vec::new(),
            stmts: Vec::new(),
            fields: Vec::new(),
            params: Vec::new(),
            specs: Vec::new(),
        };
        let first = parser.next();
        parser.outcome(first)?;
        Ok(parser)
    }

    pub(crate) fn in_arena<'n>(self, arena: &'n Bump) -> Parser<'t, 'n> {
        Parser {
            texts: self.texts,
            arena,
            src: self.src,
            scanner: self.scanner,
            failure: self.failure,
            comments: self.comments,
            group: self.group,
            lead_comment: self.lead_comment,
            line_comment: self.line_comment,
            pos: self.pos,
            line: self.line,
            tok: self.tok,
            expr_level: self.expr_level,
            in_rhs: self.in_rhs,
            depth: self.depth,
            limit: self.limit,
            brackets: self.brackets,
            imports_done: self.imports_done,
            exprs: emptied(self.exprs),
            stmts: emptied(self.stmts),
            fields: emptied(self.fields),
            params: emptied(self.params),
            specs: emptied(self.specs),
        }
    }

    pub(crate) const fn comments(&self) -> &Comments<'t> {
        &self.comments
    }

    pub(crate) const fn lines(&self) -> &Lines {
        self.scanner.lines()
    }

    pub(crate) fn is_on_line_of(&self, end: Pos) -> bool {
        self.tok != Token::Eof
            && end.is_valid()
            && self.lines().index(end) + 1 == self.line as usize
    }

    pub(crate) const fn next_token(&self) -> (Token, Pos) {
        (self.tok, self.pos)
    }

    pub(crate) fn merge_lines(
        &mut self,
        merge: impl FnOnce(&mut Comments<'t>, &mut MergedLines<'_>),
    ) {
        let comments = &mut self.comments;
        self.line -= self.scanner.merge_lines(|lines| merge(comments, lines));
    }

    fn outcome<T>(&mut self, result: Parse<T>) -> Failed<T> {
        result.map_err(|Stopped| {
            self.failure
                .take()
                .unwrap_or(ParseFailure::Error(FormatError::Unsafe))
        })
    }

    #[cold]
    fn stop<T>(&mut self, failure: impl Into<ParseFailure>) -> Parse<T> {
        self.failure = Some(failure.into());
        Err(Stopped)
    }

    #[cold]
    fn fail<T>(&mut self, pos: Pos, message: impl Into<String>) -> Parse<T> {
        let error = at(self.src, pos, message.into());
        self.stop(error)
    }

    fn at_newline(&self) -> bool {
        self.tok == Token::Semicolon && self.scanner.at_automatic_semicolon()
    }

    fn found(&self) -> String {
        if self.at_newline() {
            "newline".to_owned()
        } else if self.tok.is_literal() {
            self.scanner.text(self.tok).into_owned()
        } else {
            format!("'{}'", self.tok.as_str())
        }
    }

    #[cold]
    fn fail_expected<T>(&mut self, pos: Pos, what: &str) -> Parse<T> {
        if pos == self.pos {
            return self.fail(pos, format!("expected {what}, found {}", self.found()));
        }
        self.fail(pos, format!("expected {what}"))
    }

    fn alloc_text(&self, text: Cow<'t, str>) -> &'t str {
        match text {
            Cow::Borrowed(text) => text,
            Cow::Owned(text) => self.texts.alloc_str(&text),
        }
    }

    fn take_exprs(&mut self, start: usize) -> &'s mut [Expr<'s>] {
        let count = self.exprs.len() - start;
        if count == 0 {
            return &mut [];
        }
        if count == 1
            && let Some(x) = self.exprs.pop()
        {
            return self.arena.alloc_with(|| [x]);
        }
        self.arena.alloc_slice_fill_iter(self.exprs.drain(start..))
    }

    fn take_fields(&mut self, start: usize) -> &'s mut [Field<'s>] {
        self.arena.alloc_slice_fill_iter(self.fields.drain(start..))
    }

    fn take_stmts(&mut self, start: usize) -> &'s mut [Stmt<'s>] {
        self.arena.alloc_slice_fill_iter(self.stmts.drain(start..))
    }

    fn pack_index(
        &mut self,
        x: Expr<'s>,
        lbrack: Pos,
        args: &'s mut [Expr<'s>],
        rbrack: Pos,
    ) -> Expr<'s> {
        if let [index] = args {
            return Expr::Index(self.arena.alloc_with(|| IndexExpr {
                start: x.pos(),
                x,
                lbrack,
                index: index.take(),
                rbrack,
            }));
        }
        Expr::IndexList(self.arena.alloc_with(|| IndexListExpr {
            start: x.pos(),
            x,
            lbrack,
            indices: args,
            rbrack,
        }))
    }

    fn split_name(&self, x: Expr<'s>, force: bool) -> Split<'s> {
        match x {
            Expr::Ident(name) => Split::Name(name, None),
            Expr::Binary(binary) if binary.op == Token::Mul => match binary.x {
                Expr::Ident(name) if force || binary.y.is_type_element() => {
                    let star = StarExpr {
                        star: binary.op_pos,
                        x: binary.y.take(),
                    };
                    Split::Name(name, Some(Expr::Star(self.arena.alloc(star))))
                }
                _ => Split::Whole(Expr::Binary(binary)),
            },
            Expr::Binary(binary) if binary.op == Token::Or => {
                let force = force || binary.y.is_type_element();
                let x = binary.x.take();
                let y = binary.y.take();
                let op_pos = binary.op_pos;
                let join = |x| {
                    *binary = BinaryExpr::new(x, op_pos, Token::Or, y);
                    Expr::Binary(binary)
                };
                match self.split_name(x, force) {
                    Split::Name(name, Some(lhs)) => Split::Name(name, Some(join(lhs))),
                    Split::Name(name, None) => Split::Whole(join(Expr::Ident(name))),
                    Split::Whole(x) => Split::Whole(join(x)),
                }
            }
            Expr::Call(call) => match call.fun {
                Expr::Ident(name)
                    if call.args.len() == 1
                        && !call.ellipsis.is_valid()
                        && (force || call.args[0].is_type_element()) =>
                {
                    let paren = ParenExpr {
                        lparen: call.lparen,
                        x: call.args[0].take(),
                        rparen: call.rparen,
                    };
                    Split::Name(name, Some(Expr::Paren(self.arena.alloc(paren))))
                }
                _ => Split::Whole(Expr::Call(call)),
            },
            _ => Split::Whole(x),
        }
    }

    fn deeper(&mut self) -> Parse<()> {
        self.depth += 1;
        if self.depth > self.limit {
            return self.stop_too_deep();
        }
        Ok(())
    }

    #[cold]
    fn stop_too_deep(&mut self) -> Parse<()> {
        let message = "exceeded max nesting depth".to_owned();
        self.stop(ParseFailure::TooDeep(at(self.src, self.pos, message)))
    }

    fn advance(&mut self) -> Parse<()> {
        let token = match self.scanner.scan() {
            Ok(token) => token,
            Err(error) => return self.stop(scan_failure(self.src, *error)),
        };
        match token {
            Token::LParen | Token::LBrack | Token::LBrace => {
                if self.brackets == MAX_OPEN_BRACKETS {
                    return self.stop(FormatError::TooDeep);
                }
                self.brackets += 1;
            }
            Token::RParen | Token::RBrack | Token::RBrace => {
                self.brackets = self.brackets.saturating_sub(1);
            }
            _ => {}
        }
        self.pos = self.scanner.pos();
        self.line = self.scanner.line();
        self.tok = token;
        Ok(())
    }

    fn consume_comment_group(&mut self, blank_lines: u32) -> Parse<(CommentId, u32)> {
        let mut end_line = self.line;
        while self.tok == Token::Comment {
            if self.line > end_line + blank_lines {
                break;
            }
            end_line = self.scanner.current_line();
            self.group.push(Comment {
                slash: Cell::new(self.pos),
                text: self.alloc_text(self.scanner.text(Token::Comment)),
            });
            self.advance()?;
        }
        let list = self.texts.alloc_slice_fill_iter(self.group.drain(..));
        Ok((self.comments.push(CommentGroup { list }), end_line))
    }

    fn next(&mut self) -> Parse<()> {
        self.lead_comment = None;
        self.line_comment = None;
        let previous = self.line;
        self.advance()?;
        if self.tok == Token::Comment {
            return self.next_comments(previous);
        }
        Ok(())
    }

    fn next_comments(&mut self, previous: u32) -> Parse<()> {
        let mut comment = None;
        if self.line == previous {
            let (id, end_line) = self.consume_comment_group(0)?;
            comment = Some(id);
            if self.line != end_line || matches!(self.tok, Token::Semicolon | Token::Eof) {
                self.line_comment = comment;
            }
        }
        let mut end_line = None;
        while self.tok == Token::Comment {
            let (id, line) = self.consume_comment_group(1)?;
            comment = Some(id);
            end_line = Some(line);
        }
        if end_line.map_or(0, |line| line + 1) == self.line {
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
        if self.tok != tok && self.at_newline() {
            return self.fail(self.pos, format!("missing ',' before newline in {context}"));
        }
        self.expect(tok)
    }

    fn expect_semi(&mut self) -> Parse<Option<CommentId>> {
        match self.tok {
            Token::RParen | Token::RBrace => Ok(None),
            Token::Semicolon if !self.at_newline() => {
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

    fn at_comma(&mut self, context: &str, follow: Token) -> Parse<bool> {
        if self.tok == Token::Comma {
            return Ok(true);
        }
        if self.tok == follow {
            return Ok(false);
        }
        let newline = if self.at_newline() {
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
        let name = self.scanner.source_text();
        let ident = Ident {
            pos: self.pos,
            name,
        };
        self.next()?;
        Ok(ident)
    }

    fn shared_name(&mut self) -> Parse<&'s Ident<'s>> {
        if self.tok != Token::Ident {
            return self.fail_expected(self.pos, "'IDENT'");
        }
        let pos = self.pos;
        let name = self.scanner.source_text();
        let ident = self.arena.alloc_with(|| Ident { pos, name });
        self.next()?;
        Ok(ident)
    }

    fn ident(&mut self) -> Parse<Expr<'s>> {
        self.shared_name().map(Expr::Ident)
    }

    fn ident_list(&mut self) -> Parse<&'s mut [Expr<'s>]> {
        let start = self.exprs.len();
        let first = self.ident()?;
        self.exprs.push(first);
        self.more_idents(start)
    }

    fn more_idents(&mut self, start: usize) -> Parse<&'s mut [Expr<'s>]> {
        while self.tok == Token::Comma {
            self.next()?;
            let ident = self.ident()?;
            self.exprs.push(ident);
        }
        Ok(self.take_exprs(start))
    }

    fn push_exprs(&mut self, in_rhs: bool) -> Parse<()> {
        let old = mem::replace(&mut self.in_rhs, in_rhs);
        let x = self.expr()?;
        self.exprs.push(x);
        while self.tok == Token::Comma {
            self.next()?;
            let x = self.expr()?;
            self.exprs.push(x);
        }
        self.in_rhs = old;
        Ok(())
    }

    fn expr_list(&mut self, in_rhs: bool) -> Parse<&'s mut [Expr<'s>]> {
        let start = self.exprs.len();
        self.push_exprs(in_rhs)?;
        Ok(self.take_exprs(start))
    }

    fn typ(&mut self) -> Parse<Expr<'s>> {
        match self.try_type()? {
            Some(typ) => Ok(typ),
            None => self.fail_expected(self.pos, "type"),
        }
    }

    fn qualified_ident(&mut self, ident: Option<&'s Ident<'s>>) -> Parse<Expr<'s>> {
        let typ = self.type_name(ident)?;
        if self.tok == Token::LBrack {
            return self.type_instance(typ);
        }
        Ok(typ)
    }

    fn type_name(&mut self, ident: Option<&'s Ident<'s>>) -> Parse<Expr<'s>> {
        let ident = match ident {
            Some(ident) => ident,
            None => self.shared_name()?,
        };
        if self.tok != Token::Period {
            return Ok(Expr::Ident(ident));
        }
        self.next()?;
        let sel = self.name()?;
        Ok(Expr::Selector(self.arena.alloc_with(|| SelectorExpr {
            start: ident.pos,
            x: Expr::Ident(ident),
            sel,
        })))
    }

    fn array_type(&mut self, lbrack: Pos, mut len: Option<Expr<'s>>) -> Parse<Expr<'s>> {
        if len.is_none() {
            self.expr_level += 1;
            if self.tok == Token::Ellipsis {
                len = Some(Expr::Ellipsis(self.arena.alloc_with(|| Ellipsis {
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
        Ok(Expr::Array(self.arena.alloc_with(|| ArrayType {
            lbrack,
            len,
            elt,
        })))
    }

    fn array_field_or_instance(
        &mut self,
        name: &'s Ident<'s>,
    ) -> Parse<(Option<&'s Ident<'s>>, Expr<'s>)> {
        let lbrack = self.expect(Token::LBrack)?;
        let mut trailing_comma = Pos::NONE;
        let start = self.exprs.len();
        if self.tok != Token::RBrack {
            self.expr_level += 1;
            self.push_rhs()?;
            while self.tok == Token::Comma {
                let comma = self.pos;
                self.next()?;
                if self.tok == Token::RBrack {
                    trailing_comma = comma;
                    break;
                }
                self.push_rhs()?;
            }
            self.expr_level -= 1;
        }
        let rbrack = self.expect(Token::RBrack)?;
        let args = self.take_exprs(start);
        if args.is_empty() {
            let elt = self.typ()?;
            let array = ArrayType {
                lbrack,
                len: None,
                elt,
            };
            return Ok((Some(name), Expr::Array(self.arena.alloc(array))));
        }
        if let [len] = args
            && let Some(elt) = self.try_type()?
        {
            if trailing_comma.is_valid() {
                return self.fail(trailing_comma, "unexpected comma; expecting ]");
            }
            let array = ArrayType {
                lbrack,
                len: Some(len.take()),
                elt,
            };
            return Ok((Some(name), Expr::Array(self.arena.alloc(array))));
        }
        let index = self.pack_index(Expr::Ident(name), lbrack, args, rbrack);
        Ok((None, index))
    }

    fn push_rhs(&mut self) -> Parse<()> {
        let x = self.rhs()?;
        self.exprs.push(x);
        Ok(())
    }

    fn push_type(&mut self) -> Parse<()> {
        let typ = self.typ()?;
        self.exprs.push(typ);
        Ok(())
    }

    fn field_decl(&mut self) -> Parse<Field<'s>> {
        let doc = self.lead_comment;
        let mut names: &'s mut [Expr<'s>] = &mut [];
        let typ = match self.tok {
            Token::Ident => {
                let name = self.shared_name()?;
                match self.tok {
                    Token::Period => self.qualified_ident(Some(name))?,
                    Token::String | Token::Semicolon | Token::RBrace => Expr::Ident(name),
                    Token::LBrack => {
                        let (name, typ) = self.array_field_or_instance(name)?;
                        if let Some(name) = name {
                            names = self.arena.alloc([Expr::Ident(name)]);
                        }
                        typ
                    }
                    _ => {
                        let start = self.exprs.len();
                        self.exprs.push(Expr::Ident(name));
                        names = self.more_idents(start)?;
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
                Expr::Star(self.arena.alloc_with(|| StarExpr { star, x }))
            }
            Token::LParen => return self.fail(self.pos, "cannot parenthesize embedded type"),
            _ => return self.fail_expected(self.pos, "field name or embedded type"),
        };
        let mut tag = None;
        if self.tok == Token::String {
            tag = Some(self.basic_lit()?);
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

    fn basic_lit(&mut self) -> Parse<&'s mut BasicLit<'s>> {
        let lit = self.arena.alloc_with(|| BasicLit {
            pos: self.pos,
            end: self.scanner.end(),
            kind: self.tok,
            value: self.alloc_text(self.scanner.text(self.tok)),
        });
        self.next()?;
        Ok(lit)
    }

    fn struct_type(&mut self) -> Parse<Expr<'s>> {
        let pos = self.expect(Token::Struct)?;
        let opening = self.expect(Token::LBrace)?;
        let start = self.fields.len();
        while matches!(self.tok, Token::Ident | Token::Mul | Token::LParen) {
            let field = self.field_decl()?;
            self.fields.push(field);
        }
        let list = self.take_fields(start);
        let closing = self.expect(Token::RBrace)?;
        Ok(Expr::Struct(self.arena.alloc_with(|| StructType {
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
        Ok(Expr::Ellipsis(
            self.arena.alloc_with(|| Ellipsis { pos, elt }),
        ))
    }

    fn param_decl(&mut self, name: Option<&'s Ident<'s>>, type_sets: bool) -> Parse<Param<'s>> {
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
                None => self.shared_name()?,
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

    fn param_union(&mut self, name: &'s Ident<'s>, type_sets: bool) -> Parse<Param<'s>> {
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
        first: Option<(&'s Ident<'s>, Option<Expr<'s>>)>,
        closing: Token,
        dots_ok: bool,
    ) -> Parse<&'s mut [Field<'s>]> {
        let type_params = closing == Token::RBrack;
        let start = first.as_ref().map_or(self.pos, |(name, _)| name.pos);
        let first_param = self.params.len();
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
            self.params.push(param);
            if !self.at_comma("parameter list", closing)? {
                break;
            }
            self.next()?;
        }
        self.check_params(first_param, start, type_params)?;
        self.check_dots(first_param, dots_ok)?;
        Ok(self.group_params(first_param))
    }

    fn check_params(&mut self, first: usize, start: Pos, type_params: bool) -> Parse<()> {
        let list = &self.params[first..];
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

    fn check_dots(&mut self, first: usize, dots_ok: bool) -> Parse<()> {
        let list = &self.params[first..];
        for (index, param) in list.iter().enumerate() {
            let Some(Expr::Ellipsis(dots)) = &param.typ else {
                continue;
            };
            let pos = dots.pos;
            if !dots_ok {
                return self.fail(pos, "invalid use of ...");
            }
            if index + 1 < list.len() {
                return self.fail(pos, "can only use ... with final parameter");
            }
        }
        Ok(())
    }

    fn group_params(&mut self, first: usize) -> &'s mut [Field<'s>] {
        let has_named = self.params[first..]
            .iter()
            .any(|param| param.name.is_some() && param.typ.is_some());
        let first_field = self.fields.len();
        let first_name = self.exprs.len();
        for index in first..self.params.len() {
            let param = &mut self.params[index];
            let (name, typ) = match (param.name, param.typ.take()) {
                (Some(name), None) if has_named => {
                    self.exprs.push(Expr::Ident(name));
                    continue;
                }
                (Some(name), None) => (None, Expr::Ident(name)),
                (name, Some(typ)) => (name, typ),
                (None, None) => continue,
            };
            self.exprs.extend(name.map(Expr::Ident));
            let names = self.take_exprs(first_name);
            self.fields.push(Field {
                doc: None,
                names,
                typ,
                tag: None,
                comment: None,
            });
        }
        self.params.truncate(first);
        self.exprs.truncate(first_name);
        self.take_fields(first_field)
    }

    fn type_parameters(&mut self) -> Parse<FieldList<'s>> {
        let opening = self.expect(Token::LBrack)?;
        let mut list: &'s mut [Field<'s>] = &mut [];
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
        let mut list: &'s mut [Field<'s>] = &mut [];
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
            list: self.arena.alloc([Field {
                doc: None,
                names: &mut [],
                typ,
                tag: None,
                comment: None,
            }]),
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
        let mut names: &'s mut [Expr<'s>] = &mut [];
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
                let start = self.exprs.len();
                self.exprs.push(x);
                if self.at_comma("type argument list", Token::RBrack)? {
                    self.next()?;
                    self.type_arguments()?;
                }
                let list = self.take_exprs(start);
                let rbrack = self.expect_closing(Token::RBrack, "type argument list")?;
                self.pack_index(Expr::Ident(ident), lbrack, list, rbrack)
            }
            Expr::Ident(ident) if self.tok == Token::LParen => {
                names = self.arena.alloc([Expr::Ident(ident)]);
                let typ = self.method_type(Pos::NONE)?;
                Expr::Func(self.arena.alloc(typ))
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
            x = Expr::Binary(self.arena.alloc(BinaryExpr::new(x, op_pos, Token::Or, y)));
        }
        self.depth = outer;
        Ok(x)
    }

    fn embedded_term(&mut self) -> Parse<Expr<'s>> {
        if self.tok == Token::Tilde {
            let op_pos = self.pos;
            self.next()?;
            let x = self.typ()?;
            return Ok(Expr::Unary(self.arena.alloc_with(|| UnaryExpr {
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
        let start = self.fields.len();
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
                    names: &mut [],
                    typ,
                    tag: None,
                    comment: None,
                }
            };
            field.comment = self.expect_semi()?;
            self.fields.push(field);
        }
        let list = self.take_fields(start);
        let closing = self.expect(Token::RBrace)?;
        Ok(Expr::Interface(self.arena.alloc_with(|| InterfaceType {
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
        Ok(Expr::Map(self.arena.alloc_with(|| MapType {
            pos,
            key,
            value,
        })))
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
        Ok(Expr::Chan(self.arena.alloc_with(|| ChanType {
            begin,
            arrow,
            dir,
            value,
        })))
    }

    fn type_arguments(&mut self) -> Parse<()> {
        self.expr_level += 1;
        while !matches!(self.tok, Token::RBrack | Token::Eof) {
            self.push_type()?;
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
        let start = self.exprs.len();
        self.type_arguments()?;
        let list = self.take_exprs(start);
        let closing = self.expect_closing(Token::RBrack, "type argument list")?;
        if list.is_empty() {
            return self.fail_expected(closing, "type argument list");
        }
        Ok(self.pack_index(typ, opening, list, closing))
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
                Expr::Star(self.arena.alloc_with(|| StarExpr { star, x }))
            }
            Token::Func => {
                let typ = self.func_type()?;
                Expr::Func(self.arena.alloc(typ))
            }
            Token::Interface => self.interface_type()?,
            Token::Map => self.map_type()?,
            Token::Chan | Token::Arrow => self.chan_type()?,
            Token::LParen => {
                let lparen = self.pos;
                self.next()?;
                let x = self.typ()?;
                let rparen = self.expect(Token::RParen)?;
                Expr::Paren(self.arena.alloc_with(|| ParenExpr { lparen, x, rparen }))
            }
            _ => {
                self.depth -= 1;
                return Ok(None);
            }
        };
        self.depth -= 1;
        Ok(Some(typ))
    }

    fn stmt_list(&mut self) -> Parse<&'s mut [Stmt<'s>]> {
        let start = self.stmts.len();
        while !matches!(
            self.tok,
            Token::Case | Token::Default | Token::RBrace | Token::Eof
        ) {
            let stmt = self.stmt()?;
            self.stmts.push(stmt);
        }
        Ok(self.take_stmts(start))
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
            return Ok(Expr::Func(self.arena.alloc(typ)));
        }
        self.expr_level += 1;
        let body = self.block()?;
        self.expr_level -= 1;
        Ok(Expr::FuncLit(
            self.arena.alloc_with(|| FuncLit { typ, body }),
        ))
    }

    fn operand(&mut self) -> Parse<Expr<'s>> {
        match self.tok {
            Token::Ident => self.ident(),
            Token::Int | Token::Float | Token::Imag | Token::Char | Token::String => {
                self.basic_lit().map(Expr::BasicLit)
            }
            Token::LParen => {
                let lparen = self.pos;
                self.next()?;
                self.expr_level += 1;
                let x = self.rhs()?;
                self.expr_level -= 1;
                let rparen = self.expect(Token::RParen)?;
                Ok(Expr::Paren(self.arena.alloc_with(|| ParenExpr {
                    lparen,
                    x,
                    rparen,
                })))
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
        Ok(Expr::TypeAssert(self.arena.alloc_with(|| TypeAssertExpr {
            start: x.pos(),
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
        let start = self.exprs.len();
        self.exprs.extend(low);
        while self.tok == Token::Comma {
            self.next()?;
            if !matches!(self.tok, Token::RBrack | Token::Eof) {
                self.push_type()?;
            }
        }
        self.expr_level -= 1;
        let rbrack = self.expect(Token::RBrack)?;
        let args = self.take_exprs(start);
        Ok(self.pack_index(x, lbrack, args, rbrack))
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
        Ok(Expr::Slice(self.arena.alloc_with(|| SliceExpr {
            start: x.pos(),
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
        let start = self.exprs.len();
        let mut ellipsis = Pos::NONE;
        while !matches!(self.tok, Token::RParen | Token::Eof) && !ellipsis.is_valid() {
            self.push_rhs()?;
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
        let args = self.take_exprs(start);
        Ok(Expr::Call(self.arena.alloc_with(|| CallExpr {
            start: fun.pos(),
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
        Ok(Expr::KeyValue(self.arena.alloc_with(|| KeyValueExpr {
            start: key.pos(),
            key,
            colon,
            value,
        })))
    }

    fn literal_value(&mut self, typ: Option<Expr<'s>>) -> Parse<Expr<'s>> {
        self.deeper()?;
        let lbrace = self.expect(Token::LBrace)?;
        let start = self.exprs.len();
        self.expr_level += 1;
        while !matches!(self.tok, Token::RBrace | Token::Eof) {
            let element = self.element()?;
            self.exprs.push(element);
            if !self.at_comma("composite literal", Token::RBrace)? {
                break;
            }
            self.next()?;
        }
        self.expr_level -= 1;
        let rbrace = self.expect_closing(Token::RBrace, "composite literal")?;
        self.depth -= 1;
        let elts = self.take_exprs(start);
        Ok(Expr::CompositeLit(self.arena.alloc_with(|| CompositeLit {
            start: typ.as_ref().map_or(lbrace, Expr::pos),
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
                            let start = x.pos();
                            Expr::Selector(self.arena.alloc_with(|| SelectorExpr { start, x, sel }))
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
                Expr::Unary(self.arena.alloc_with(|| UnaryExpr { op_pos: pos, op, x }))
            }
            Token::Arrow => {
                self.next()?;
                match self.unary_expr()? {
                    Expr::Chan(chan) => {
                        self.reassociate(chan, pos)?;
                        Expr::Chan(chan)
                    }
                    x => Expr::Unary(self.arena.alloc_with(|| UnaryExpr { op_pos: pos, op, x })),
                }
            }
            Token::Mul => {
                self.next()?;
                let x = self.unary_expr()?;
                Expr::Star(self.arena.alloc_with(|| StarExpr { star: pos, x }))
            }
            _ => self.primary_expr(None)?,
        };
        self.depth -= 1;
        Ok(x)
    }

    fn reassociate(&mut self, chan: &mut ChanType<'s>, arrow: Pos) -> Parse<()> {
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
            x = Expr::Binary(self.arena.alloc(BinaryExpr::new(x, op_pos, op, y)));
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
        let start = self.exprs.len();
        self.push_exprs(false)?;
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
                let lhs = self.take_exprs(start);
                let y = self.rhs()?;
                return Ok(Simple::Range {
                    lhs,
                    tok_pos,
                    tok,
                    range,
                    x: y,
                });
            }
            let lhs = self.take_exprs(start);
            let rhs = self.expr_list(true)?;
            return Ok(Simple::Stmt(Stmt::Assign(self.arena.alloc_with(|| {
                AssignStmt {
                    lhs,
                    tok_pos,
                    tok,
                    rhs,
                }
            }))));
        }
        let x = self.single_expr(start)?;
        Ok(Simple::Stmt(match tok {
            Token::Colon => {
                self.next()?;
                if mode != SimpleMode::LabelOk || x.as_ident().is_none() {
                    return self.fail(tok_pos, "illegal label declaration");
                }
                let stmt = self.stmt()?;
                Stmt::Labeled(self.arena.alloc_with(|| LabeledStmt {
                    label: x,
                    colon: tok_pos,
                    stmt,
                }))
            }
            Token::Arrow => {
                self.next()?;
                let value = self.rhs()?;
                Stmt::Send(self.arena.alloc_with(|| SendStmt {
                    chan: x,
                    arrow: tok_pos,
                    value,
                }))
            }
            Token::Inc | Token::Dec => {
                self.next()?;
                Stmt::IncDec(self.arena.alloc_with(|| IncDecStmt { x, tok_pos, tok }))
            }
            _ => Stmt::Expr(self.arena.alloc(x)),
        }))
    }

    fn single_expr(&mut self, start: usize) -> Parse<Expr<'s>> {
        let first = self.exprs[start].pos();
        match self.exprs.pop() {
            Some(x) if self.exprs.len() == start => Ok(x),
            _ => self.fail_expected(first, "1 expression"),
        }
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
        let mut results: &'s mut [Expr<'s>] = &mut [];
        if !matches!(self.tok, Token::Semicolon | Token::RBrace) {
            results = self.expr_list(true)?;
        }
        let _ = self.expect_semi()?;
        Ok(Stmt::Return(
            self.arena.alloc_with(|| ReturnStmt { pos, results }),
        ))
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
        Ok(Stmt::Branch(self.arena.alloc_with(|| BranchStmt {
            pos,
            tok,
            label,
        })))
    }

    fn condition(&mut self, stmt: Stmt<'s>, want: &str) -> Parse<Expr<'s>> {
        let found = match stmt {
            Stmt::Expr(x) => return Ok(x.take()),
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
                semicolon = Some((self.pos, self.at_newline()));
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
                    Stmt::Block(self.arena.alloc(block))
                }
                _ => return self.fail_expected(self.pos, "if statement or block"),
            });
        } else {
            let _ = self.expect_semi()?;
        }
        self.depth -= 1;
        Ok(Stmt::If(self.arena.alloc_with(|| IfStmt {
            pos,
            init,
            cond,
            body,
            otherwise,
        })))
    }

    fn case_clause(&mut self) -> Parse<Stmt<'s>> {
        let pos = self.pos;
        let mut list: &'s mut [Expr<'s>] = &mut [];
        if self.tok == Token::Case {
            self.next()?;
            list = self.expr_list(true)?;
        } else {
            let _ = self.expect(Token::Default)?;
        }
        let colon = self.expect(Token::Colon)?;
        let body = self.stmt_list()?;
        Ok(Stmt::Case(self.arena.alloc_with(|| CaseClause {
            pos,
            list,
            colon,
            body,
        })))
    }

    fn is_type_switch_guard(&mut self, stmt: &Stmt<'s>) -> Parse<bool> {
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
        let start = self.stmts.len();
        while matches!(self.tok, Token::Case | Token::Default) {
            let clause = clause(self)?;
            self.stmts.push(clause);
        }
        let list = self.take_stmts(start);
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
            Some(assign) if guard => Stmt::TypeSwitch(self.arena.alloc_with(|| TypeSwitchStmt {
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
                Stmt::Switch(self.arena.alloc_with(|| SwitchStmt {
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
            let start = self.exprs.len();
            self.push_exprs(false)?;
            let tok_pos = self.pos;
            let tok = self.tok;
            if matches!(tok, Token::Assign | Token::Define) {
                let lhs = self.take_exprs(start);
                if lhs.len() > 2 {
                    return self.fail_expected(lhs[0].pos(), "1 or 2 expressions");
                }
                self.next()?;
                let rhs = self.rhs()?;
                let rhs = self.arena.alloc([rhs]);
                comm = Some(Stmt::Assign(self.arena.alloc_with(|| AssignStmt {
                    lhs,
                    tok_pos,
                    tok,
                    rhs,
                })));
            } else {
                let x = self.single_expr(start)?;
                comm = Some(if tok == Token::Arrow {
                    self.next()?;
                    let value = self.rhs()?;
                    Stmt::Send(self.arena.alloc_with(|| SendStmt {
                        chan: x,
                        arrow: tok_pos,
                        value,
                    }))
                } else {
                    Stmt::Expr(self.arena.alloc(x))
                });
            }
        } else {
            let _ = self.expect(Token::Default)?;
        }
        let colon = self.expect(Token::Colon)?;
        let body = self.stmt_list()?;
        Ok(Stmt::Comm(self.arena.alloc_with(|| CommClause {
            pos,
            comm,
            colon,
            body,
        })))
    }

    fn select_stmt(&mut self) -> Parse<Stmt<'s>> {
        let pos = self.expect(Token::Select)?;
        let body = self.clauses(Self::comm_clause)?;
        Ok(Stmt::Select(
            self.arena.alloc_with(|| SelectStmt { pos, body }),
        ))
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
                let x = self.rhs()?;
                let lhs: &'s mut [Expr<'s>] = &mut [];
                range = Some((lhs, Pos::NONE, Token::Illegal, x));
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
            if let [_, _, .., extra] = &*lhs {
                return self.fail_expected(extra.pos(), "at most 2 expressions");
            }
            let mut lhs = lhs.iter_mut().map(Expr::take);
            return Ok(Stmt::Range(self.arena.alloc_with(|| RangeStmt {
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
        Ok(Stmt::For(self.arena.alloc_with(|| ForStmt {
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
                let node = self.gen_decl(self.tok)?;
                Stmt::Decl(self.arena.alloc(node))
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
            Token::Go => {
                let node = self.call_stmt(Token::Go)?;
                Stmt::Go(self.arena.alloc(node))
            }
            Token::Defer => {
                let node = self.call_stmt(Token::Defer)?;
                Stmt::Defer(self.arena.alloc(node))
            }
            Token::Return => self.return_stmt()?,
            Token::Break | Token::Continue | Token::Goto | Token::Fallthrough => {
                self.branch_stmt(self.tok)?
            }
            Token::LBrace => {
                let block = self.block()?;
                let _ = self.expect_semi()?;
                Stmt::Block(self.arena.alloc(block))
            }
            Token::If => self.if_stmt()?,
            Token::Switch => self.switch_stmt()?,
            Token::Select => self.select_stmt()?,
            Token::For => self.for_stmt()?,
            Token::Semicolon => {
                let semicolon = self.pos;
                self.next()?;
                Stmt::Empty(self.arena.alloc(semicolon))
            }
            Token::RBrace => Stmt::Empty(self.arena.alloc(self.pos)),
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
            name = Some(Expr::Ident(self.arena.alloc_with(|| Ident {
                pos: self.pos,
                name: ".",
            })));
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
        Ok(Spec::Import(self.arena.alloc_with(|| ImportSpec {
            doc,
            name,
            path: *path,
            comment,
            end_pos: Pos::NONE,
        })))
    }

    fn value_spec(&mut self, doc: Option<CommentId>, keyword: Token) -> Parse<Spec<'s>> {
        let names = self.ident_list()?;
        let mut typ = None;
        let mut values: &'s mut [Expr<'s>] = &mut [];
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
        Ok(Spec::Value(self.arena.alloc_with(|| ValueSpec {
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
                match self.split_name(x, self.tok == Token::Comma) {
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
        Ok(Spec::Type(self.arena.alloc_with(|| TypeSpec {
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
        let first = self.specs.len();
        if self.tok == Token::LParen {
            lparen = self.pos;
            self.next()?;
            while !matches!(self.tok, Token::RParen | Token::Eof) {
                let spec = self.spec(self.lead_comment, keyword)?;
                self.specs.push(spec);
            }
            rparen = self.expect(Token::RParen)?;
            let _ = self.expect_semi()?;
        } else {
            let spec = self.spec(None, keyword)?;
            self.specs.push(spec);
        }
        let specs = self.arena.alloc_slice_fill_iter(self.specs.drain(first..));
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

    fn package_clause(&mut self) -> Parse<File<'s>> {
        let doc = self.lead_comment;
        let package = self.expect(Token::Package)?;
        let name = self.ident()?;
        let _ = self.expect_semi()?;
        Ok(File {
            doc,
            package,
            name,
            decls: Vec::new(),
        })
    }

    pub(crate) fn header(&mut self) -> Failed<File<'s>> {
        let clause = self.package_clause();
        let mut file = self.outcome(clause)?;
        while self.tok == Token::Import
            && let Some(decl) = self.next_decl()?
        {
            file.decls.push(decl);
        }
        Ok(file)
    }

    pub(crate) fn next_decl(&mut self) -> Failed<Option<Decl<'s>>> {
        if self.tok == Token::Eof {
            return Ok(None);
        }
        let decl = self.decl();
        self.outcome(decl).map(Some)
    }

    fn decl(&mut self) -> Parse<Decl<'s>> {
        match self.tok {
            Token::Import if self.imports_done => {
                self.fail(self.pos, "imports must appear before other declarations")
            }
            Token::Import | Token::Const | Token::Var | Token::Type => {
                self.imports_done |= self.tok != Token::Import;
                let decl = self.gen_decl(self.tok)?;
                Ok(Decl::Gen(self.arena.alloc_with(|| decl)))
            }
            Token::Func => {
                self.imports_done = true;
                let decl = self.func_decl()?;
                Ok(Decl::Func(self.arena.alloc_with(|| decl)))
            }
            _ => self.fail_expected(self.pos, "declaration"),
        }
    }
}
