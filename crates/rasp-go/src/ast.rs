use std::cell::Cell;
use std::mem;

use crate::source::Pos;
use crate::token::Token;

#[derive(Debug)]
pub struct Comment<'s> {
    pub slash: Cell<Pos>,
    pub text: &'s str,
}

impl Comment<'_> {
    pub fn end(&self) -> Pos {
        self.slash.get().after(self.text.len())
    }

    pub fn is_line(&self) -> bool {
        self.text.starts_with("//")
    }
}

#[derive(Debug)]
pub struct CommentGroup<'s> {
    pub list: &'s [Comment<'s>],
}

impl CommentGroup<'_> {
    pub fn pos(&self) -> Pos {
        self.list
            .first()
            .map_or(Pos::NONE, |first| first.slash.get())
    }

    pub fn end(&self) -> Pos {
        self.list.last().map_or(Pos::NONE, Comment::end)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CommentId(pub u32);

#[derive(Debug, Default)]
pub struct Comments<'s> {
    pub groups: Vec<CommentGroup<'s>>,
    pub order: Vec<CommentId>,
}

impl Comments<'static> {
    pub const NONE: &'static Self = &Self {
        groups: Vec::new(),
        order: Vec::new(),
    };
}

impl<'s> Comments<'s> {
    pub fn get(&self, id: CommentId) -> &CommentGroup<'s> {
        &self.groups[id.0 as usize]
    }

    pub fn push(&mut self, group: CommentGroup<'s>) -> CommentId {
        let id = CommentId(self.groups.len() as u32);
        self.groups.push(group);
        self.order.push(id);
        id
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Ident<'s> {
    pub pos: Pos,
    pub name: &'s str,
}

impl Ident<'_> {
    pub const fn end(&self) -> Pos {
        self.pos.plus(self.name.len())
    }
}

#[derive(Clone, Copy, Debug)]
pub struct BasicLit<'s> {
    pub pos: Pos,
    pub end: Pos,
    pub kind: Token,
    pub value: &'s str,
}

#[derive(Debug)]
pub struct Field<'s> {
    pub doc: Option<CommentId>,
    pub names: &'s mut [Expr<'s>],
    pub typ: Expr<'s>,
    pub tag: Option<&'s mut BasicLit<'s>>,
    pub comment: Option<CommentId>,
}

impl Field<'_> {
    pub fn pos(&self) -> Pos {
        self.names.first().unwrap_or(&self.typ).pos()
    }

    pub fn end(&self) -> Pos {
        self.tag
            .as_ref()
            .map_or_else(|| self.typ.end(), |tag| tag.end)
    }
}

#[derive(Debug, Default)]
pub struct FieldList<'s> {
    pub opening: Pos,
    pub list: &'s mut [Field<'s>],
    pub closing: Pos,
}

impl FieldList<'_> {
    pub fn pos(&self) -> Pos {
        if self.opening.is_valid() {
            return self.opening;
        }
        self.list.first().map_or(Pos::NONE, Field::pos)
    }

    pub fn end(&self) -> Pos {
        if self.closing.is_valid() {
            return self.closing.plus(1);
        }
        self.list.last().map_or(Pos::NONE, Field::end)
    }

    pub fn count(&self) -> usize {
        self.list.iter().map(|field| field.names.len().max(1)).sum()
    }
}

#[derive(Debug)]
pub struct FuncType<'s> {
    pub func: Pos,
    pub type_params: Option<FieldList<'s>>,
    pub params: FieldList<'s>,
    pub results: Option<FieldList<'s>>,
}

impl FuncType<'_> {
    pub fn pos(&self) -> Pos {
        if self.func.is_valid() {
            return self.func;
        }
        self.params.pos()
    }

    pub fn end(&self) -> Pos {
        self.results.as_ref().unwrap_or(&self.params).end()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ChanDir {
    Both,
    Send,
    Recv,
}

#[derive(Debug)]
pub struct Block<'s> {
    pub lbrace: Pos,
    pub list: &'s mut [Stmt<'s>],
    pub rbrace: Pos,
}

impl Block<'_> {
    pub const fn end(&self) -> Pos {
        self.rbrace.plus(1)
    }
}

#[derive(Debug)]
pub struct Ellipsis<'s> {
    pub pos: Pos,
    pub elt: Option<Expr<'s>>,
}

#[derive(Debug)]
pub struct FuncLit<'s> {
    pub typ: FuncType<'s>,
    pub body: Block<'s>,
}

#[derive(Debug)]
pub struct CompositeLit<'s> {
    pub start: Pos,
    pub typ: Option<Expr<'s>>,
    pub lbrace: Pos,
    pub elts: &'s mut [Expr<'s>],
    pub rbrace: Pos,
}

#[derive(Debug)]
pub struct ParenExpr<'s> {
    pub lparen: Pos,
    pub x: Expr<'s>,
    pub rparen: Pos,
}

#[derive(Debug)]
pub struct SelectorExpr<'s> {
    pub start: Pos,
    pub x: Expr<'s>,
    pub sel: Ident<'s>,
}

#[derive(Debug)]
pub struct IndexExpr<'s> {
    pub start: Pos,
    pub x: Expr<'s>,
    pub lbrack: Pos,
    pub index: Expr<'s>,
    pub rbrack: Pos,
}

#[derive(Debug)]
pub struct IndexListExpr<'s> {
    pub start: Pos,
    pub x: Expr<'s>,
    pub lbrack: Pos,
    pub indices: &'s mut [Expr<'s>],
    pub rbrack: Pos,
}

#[derive(Debug)]
pub struct SliceExpr<'s> {
    pub start: Pos,
    pub x: Expr<'s>,
    pub lbrack: Pos,
    pub low: Option<Expr<'s>>,
    pub high: Option<Expr<'s>>,
    pub max: Option<Expr<'s>>,
    pub rbrack: Pos,
}

#[derive(Debug)]
pub struct TypeAssertExpr<'s> {
    pub start: Pos,
    pub x: Expr<'s>,
    pub lparen: Pos,
    pub typ: Option<Expr<'s>>,
    pub rparen: Pos,
}

#[derive(Debug)]
pub struct CallExpr<'s> {
    pub start: Pos,
    pub fun: Expr<'s>,
    pub lparen: Pos,
    pub args: &'s mut [Expr<'s>],
    pub ellipsis: Pos,
    pub rparen: Pos,
}

#[derive(Debug)]
pub struct StarExpr<'s> {
    pub star: Pos,
    pub x: Expr<'s>,
}

#[derive(Debug)]
pub struct UnaryExpr<'s> {
    pub op_pos: Pos,
    pub op: Token,
    pub x: Expr<'s>,
}

#[derive(Clone, Copy, Debug)]
pub struct Operators {
    pub has4: bool,
    pub has5: bool,
    pub max_problem: u8,
}

impl Operators {
    fn new(x: &Expr<'_>, op: Token, y: &Expr<'_>) -> Self {
        let precedence = op.precedence();
        let mut operators = Self {
            has4: precedence == 4,
            has5: precedence == 5,
            max_problem: 0,
        };
        if let Expr::Binary(left) = x
            && left.op.precedence() >= precedence
        {
            operators.include(left.operators);
        }
        match y {
            Expr::Binary(right) if right.op.precedence() > precedence => {
                operators.include(right.operators);
            }
            Expr::Star(_) if op == Token::Quo => operators.max_problem = 5,
            Expr::Unary(right) => match (op, right.op) {
                (Token::And, Token::And | Token::Xor) => operators.max_problem = 5,
                (Token::Add, Token::Add) | (Token::Sub, Token::Sub) => {
                    operators.max_problem = operators.max_problem.max(4);
                }
                _ => {}
            },
            _ => {}
        }
        operators
    }

    fn include(&mut self, other: Self) {
        self.has4 |= other.has4;
        self.has5 |= other.has5;
        self.max_problem = self.max_problem.max(other.max_problem);
    }
}

#[derive(Debug)]
pub struct BinaryExpr<'s> {
    pub start: Pos,
    pub x: Expr<'s>,
    pub op_pos: Pos,
    pub op: Token,
    pub y: Expr<'s>,
    pub operators: Operators,
}

impl<'s> BinaryExpr<'s> {
    pub fn new(x: Expr<'s>, op_pos: Pos, op: Token, y: Expr<'s>) -> Self {
        Self {
            start: x.pos(),
            operators: Operators::new(&x, op, &y),
            x,
            op_pos,
            op,
            y,
        }
    }
}

#[derive(Debug)]
pub struct KeyValueExpr<'s> {
    pub start: Pos,
    pub key: Expr<'s>,
    pub colon: Pos,
    pub value: Expr<'s>,
}

#[derive(Debug)]
pub struct ArrayType<'s> {
    pub lbrack: Pos,
    pub len: Option<Expr<'s>>,
    pub elt: Expr<'s>,
}

#[derive(Debug)]
pub struct StructType<'s> {
    pub pos: Pos,
    pub fields: FieldList<'s>,
}

#[derive(Debug)]
pub struct InterfaceType<'s> {
    pub pos: Pos,
    pub methods: FieldList<'s>,
}

#[derive(Debug)]
pub struct MapType<'s> {
    pub pos: Pos,
    pub key: Expr<'s>,
    pub value: Expr<'s>,
}

#[derive(Debug)]
pub struct ChanType<'s> {
    pub begin: Pos,
    pub arrow: Pos,
    pub dir: ChanDir,
    pub value: Expr<'s>,
}

#[derive(Debug)]
pub enum Expr<'s> {
    Ident(&'s Ident<'s>),
    BasicLit(&'s mut BasicLit<'s>),
    Ellipsis(&'s mut Ellipsis<'s>),
    FuncLit(&'s mut FuncLit<'s>),
    CompositeLit(&'s mut CompositeLit<'s>),
    Paren(&'s mut ParenExpr<'s>),
    Selector(&'s mut SelectorExpr<'s>),
    Index(&'s mut IndexExpr<'s>),
    IndexList(&'s mut IndexListExpr<'s>),
    Slice(&'s mut SliceExpr<'s>),
    TypeAssert(&'s mut TypeAssertExpr<'s>),
    Call(&'s mut CallExpr<'s>),
    Star(&'s mut StarExpr<'s>),
    Unary(&'s mut UnaryExpr<'s>),
    Binary(&'s mut BinaryExpr<'s>),
    KeyValue(&'s mut KeyValueExpr<'s>),
    Array(&'s mut ArrayType<'s>),
    Struct(&'s mut StructType<'s>),
    Func(&'s mut FuncType<'s>),
    Interface(&'s mut InterfaceType<'s>),
    Map(&'s mut MapType<'s>),
    Chan(&'s mut ChanType<'s>),
}

impl<'s> Expr<'s> {
    pub fn pos(&self) -> Pos {
        match self {
            Self::Ident(x) => x.pos,
            Self::BasicLit(x) => x.pos,
            Self::Ellipsis(x) => x.pos,
            Self::FuncLit(x) => x.typ.pos(),
            Self::CompositeLit(x) => x.start,
            Self::Paren(x) => x.lparen,
            Self::Selector(x) => x.start,
            Self::Index(x) => x.start,
            Self::IndexList(x) => x.start,
            Self::Slice(x) => x.start,
            Self::TypeAssert(x) => x.start,
            Self::Call(x) => x.start,
            Self::Star(x) => x.star,
            Self::Unary(x) => x.op_pos,
            Self::Binary(x) => x.start,
            Self::KeyValue(x) => x.start,
            Self::Array(x) => x.lbrack,
            Self::Struct(x) => x.pos,
            Self::Func(x) => x.pos(),
            Self::Interface(x) => x.pos,
            Self::Map(x) => x.pos,
            Self::Chan(x) => x.begin,
        }
    }

    pub fn end(&self) -> Pos {
        let mut expr = self;
        loop {
            expr = match expr {
                Self::Ident(x) => return x.end(),
                Self::BasicLit(x) => return x.end,
                Self::Ellipsis(x) => match &x.elt {
                    Some(elt) => elt,
                    None => return x.pos.plus(3),
                },
                Self::FuncLit(x) => return x.body.end(),
                Self::CompositeLit(x) => return x.rbrace.plus(1),
                Self::Paren(x) => return x.rparen.plus(1),
                Self::Selector(x) => return x.sel.end(),
                Self::Index(x) => return x.rbrack.plus(1),
                Self::IndexList(x) => return x.rbrack.plus(1),
                Self::Slice(x) => return x.rbrack.plus(1),
                Self::TypeAssert(x) => return x.rparen.plus(1),
                Self::Call(x) => return x.rparen.plus(1),
                Self::Star(x) => &x.x,
                Self::Unary(x) => &x.x,
                Self::Binary(x) => &x.y,
                Self::KeyValue(x) => &x.value,
                Self::Array(x) => &x.elt,
                Self::Struct(x) => return x.fields.end(),
                Self::Func(x) => return x.end(),
                Self::Interface(x) => return x.methods.end(),
                Self::Map(x) => &x.value,
                Self::Chan(x) => &x.value,
            };
        }
    }

    pub const fn as_ident(&self) -> Option<&'s Ident<'s>> {
        match self {
            Self::Ident(ident) => Some(ident),
            _ => None,
        }
    }

    pub const fn take(&mut self) -> Self {
        mem::replace(
            self,
            Self::Ident(&Ident {
                pos: Pos::NONE,
                name: "",
            }),
        )
    }

    pub fn unparen(&self) -> &Self {
        let mut expr = self;
        while let Self::Paren(paren) = expr {
            expr = &paren.x;
        }
        expr
    }

    pub fn is_type_element(&self) -> bool {
        match self {
            Self::Array(_)
            | Self::Struct(_)
            | Self::Func(_)
            | Self::Interface(_)
            | Self::Map(_)
            | Self::Chan(_) => true,
            Self::Binary(x) => x.x.is_type_element() || x.y.is_type_element(),
            Self::Unary(x) => x.op == Token::Tilde,
            Self::Paren(x) => x.x.is_type_element(),
            _ => false,
        }
    }
}

#[derive(Debug)]
pub struct LabeledStmt<'s> {
    pub label: Expr<'s>,
    pub colon: Pos,
    pub stmt: Stmt<'s>,
}

#[derive(Debug)]
pub struct SendStmt<'s> {
    pub chan: Expr<'s>,
    pub arrow: Pos,
    pub value: Expr<'s>,
}

#[derive(Debug)]
pub struct IncDecStmt<'s> {
    pub x: Expr<'s>,
    pub tok_pos: Pos,
    pub tok: Token,
}

#[derive(Debug)]
pub struct AssignStmt<'s> {
    pub lhs: &'s mut [Expr<'s>],
    pub tok_pos: Pos,
    pub tok: Token,
    pub rhs: &'s mut [Expr<'s>],
}

#[derive(Debug)]
pub struct CallStmt<'s> {
    pub pos: Pos,
    pub call: Expr<'s>,
}

#[derive(Debug)]
pub struct ReturnStmt<'s> {
    pub pos: Pos,
    pub results: &'s mut [Expr<'s>],
}

#[derive(Debug)]
pub struct BranchStmt<'s> {
    pub pos: Pos,
    pub tok: Token,
    pub label: Option<Expr<'s>>,
}

#[derive(Debug)]
pub struct IfStmt<'s> {
    pub pos: Pos,
    pub init: Option<Stmt<'s>>,
    pub cond: Expr<'s>,
    pub body: Block<'s>,
    pub otherwise: Option<Stmt<'s>>,
}

#[derive(Debug)]
pub struct CaseClause<'s> {
    pub pos: Pos,
    pub list: &'s mut [Expr<'s>],
    pub colon: Pos,
    pub body: &'s mut [Stmt<'s>],
}

#[derive(Debug)]
pub struct SwitchStmt<'s> {
    pub pos: Pos,
    pub init: Option<Stmt<'s>>,
    pub tag: Option<Expr<'s>>,
    pub body: Block<'s>,
}

#[derive(Debug)]
pub struct TypeSwitchStmt<'s> {
    pub pos: Pos,
    pub init: Option<Stmt<'s>>,
    pub assign: Stmt<'s>,
    pub body: Block<'s>,
}

#[derive(Debug)]
pub struct CommClause<'s> {
    pub pos: Pos,
    pub comm: Option<Stmt<'s>>,
    pub colon: Pos,
    pub body: &'s mut [Stmt<'s>],
}

#[derive(Debug)]
pub struct SelectStmt<'s> {
    pub pos: Pos,
    pub body: Block<'s>,
}

#[derive(Debug)]
pub struct ForStmt<'s> {
    pub pos: Pos,
    pub init: Option<Stmt<'s>>,
    pub cond: Option<Expr<'s>>,
    pub post: Option<Stmt<'s>>,
    pub body: Block<'s>,
}

#[derive(Debug)]
pub struct RangeStmt<'s> {
    pub pos: Pos,
    pub key: Option<Expr<'s>>,
    pub value: Option<Expr<'s>>,
    pub tok_pos: Pos,
    pub tok: Token,
    pub x: Expr<'s>,
    pub body: Block<'s>,
}

#[derive(Debug)]
pub enum Stmt<'s> {
    Decl(&'s mut GenDecl<'s>),
    Empty(&'s Pos),
    Labeled(&'s mut LabeledStmt<'s>),
    Expr(&'s mut Expr<'s>),
    Send(&'s mut SendStmt<'s>),
    IncDec(&'s mut IncDecStmt<'s>),
    Assign(&'s mut AssignStmt<'s>),
    Go(&'s mut CallStmt<'s>),
    Defer(&'s mut CallStmt<'s>),
    Return(&'s mut ReturnStmt<'s>),
    Branch(&'s mut BranchStmt<'s>),
    Block(&'s mut Block<'s>),
    If(&'s mut IfStmt<'s>),
    Case(&'s mut CaseClause<'s>),
    Switch(&'s mut SwitchStmt<'s>),
    TypeSwitch(&'s mut TypeSwitchStmt<'s>),
    Comm(&'s mut CommClause<'s>),
    Select(&'s mut SelectStmt<'s>),
    For(&'s mut ForStmt<'s>),
    Range(&'s mut RangeStmt<'s>),
}

impl Stmt<'_> {
    pub fn pos(&self) -> Pos {
        match self {
            Self::Decl(s) => s.pos,
            Self::Empty(semicolon) => **semicolon,
            Self::Labeled(s) => s.label.pos(),
            Self::Expr(s) => s.pos(),
            Self::Send(s) => s.chan.pos(),
            Self::IncDec(s) => s.x.pos(),
            Self::Assign(s) => s.lhs.first().map_or(Pos::NONE, Expr::pos),
            Self::Go(s) | Self::Defer(s) => s.pos,
            Self::Return(s) => s.pos,
            Self::Branch(s) => s.pos,
            Self::Block(s) => s.lbrace,
            Self::If(s) => s.pos,
            Self::Case(s) => s.pos,
            Self::Switch(s) => s.pos,
            Self::TypeSwitch(s) => s.pos,
            Self::Comm(s) => s.pos,
            Self::Select(s) => s.pos,
            Self::For(s) => s.pos,
            Self::Range(s) => s.pos,
        }
    }
}

#[derive(Debug)]
pub struct ImportSpec<'s> {
    pub doc: Option<CommentId>,
    pub name: Option<Expr<'s>>,
    pub path: BasicLit<'s>,
    pub comment: Option<CommentId>,
    pub end_pos: Pos,
}

#[derive(Debug)]
pub struct ValueSpec<'s> {
    pub doc: Option<CommentId>,
    pub names: &'s mut [Expr<'s>],
    pub typ: Option<Expr<'s>>,
    pub values: &'s mut [Expr<'s>],
    pub comment: Option<CommentId>,
}

#[derive(Debug)]
pub struct TypeSpec<'s> {
    pub doc: Option<CommentId>,
    pub name: Expr<'s>,
    pub type_params: Option<FieldList<'s>>,
    pub assign: Pos,
    pub typ: Expr<'s>,
    pub comment: Option<CommentId>,
}

#[derive(Debug)]
pub enum Spec<'s> {
    Import(&'s mut ImportSpec<'s>),
    Value(&'s mut ValueSpec<'s>),
    Type(&'s mut TypeSpec<'s>),
}

impl Spec<'_> {
    pub fn pos(&self) -> Pos {
        match self {
            Self::Import(s) => s.pos(),
            Self::Value(s) => s.names.first().map_or(Pos::NONE, Expr::pos),
            Self::Type(s) => s.name.pos(),
        }
    }

    pub fn end(&self) -> Pos {
        match self {
            Self::Import(s) => s.end(),
            Self::Value(s) => s
                .values
                .last()
                .or(s.typ.as_ref())
                .or_else(|| s.names.last())
                .map_or(Pos::NONE, Expr::end),
            Self::Type(s) => s.typ.end(),
        }
    }
}

impl<'s> ImportSpec<'s> {
    pub fn local_name(&self) -> &'s str {
        match &self.name {
            Some(Expr::Ident(ident)) => ident.name,
            _ => "",
        }
    }

    pub fn pos(&self) -> Pos {
        self.name.as_ref().map_or(self.path.pos, Expr::pos)
    }

    pub const fn end(&self) -> Pos {
        if self.end_pos.is_valid() {
            self.end_pos
        } else {
            self.path.end
        }
    }
}

#[derive(Debug)]
pub struct GenDecl<'s> {
    pub doc: Option<CommentId>,
    pub pos: Pos,
    pub tok: Token,
    pub lparen: Pos,
    pub specs: &'s mut [Spec<'s>],
    pub rparen: Pos,
}

impl GenDecl<'_> {
    pub fn end(&self) -> Pos {
        if self.rparen.is_valid() {
            return self.rparen.plus(1);
        }
        self.specs.first().map_or(Pos::NONE, Spec::end)
    }
}

#[derive(Debug)]
pub struct FuncDecl<'s> {
    pub doc: Option<CommentId>,
    pub recv: Option<FieldList<'s>>,
    pub name: Expr<'s>,
    pub typ: FuncType<'s>,
    pub body: Option<Block<'s>>,
}

impl FuncDecl<'_> {
    pub fn end(&self) -> Pos {
        self.body
            .as_ref()
            .map_or_else(|| self.typ.end(), Block::end)
    }
}

#[derive(Debug)]
pub enum Decl<'s> {
    Gen(&'s mut GenDecl<'s>),
    Func(&'s mut FuncDecl<'s>),
}

impl Decl<'_> {
    pub fn pos(&self) -> Pos {
        match self {
            Self::Gen(d) => d.pos,
            Self::Func(d) => d.typ.pos(),
        }
    }

    pub fn end(&self) -> Pos {
        match self {
            Self::Gen(d) => d.end(),
            Self::Func(d) => d.end(),
        }
    }

    pub const fn doc(&self) -> Option<CommentId> {
        match self {
            Self::Gen(d) => d.doc,
            Self::Func(d) => d.doc,
        }
    }

    pub const fn token(&self) -> Token {
        match self {
            Self::Gen(d) => d.tok,
            Self::Func(_) => Token::Func,
        }
    }
}

#[derive(Debug)]
pub struct File<'s> {
    pub doc: Option<CommentId>,
    pub package: Pos,
    pub name: Expr<'s>,
    pub decls: Vec<Decl<'s>>,
}
