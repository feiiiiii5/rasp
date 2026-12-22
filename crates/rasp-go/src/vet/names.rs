use std::collections::{HashMap, HashSet};

use crate::ast::{
    Block, CallExpr, Decl, Expr, FieldList, File, FuncDecl, FuncType, GenDecl, Ident, Spec, Stmt,
};
use crate::source::Pos;
use crate::token::Token;
use crate::walk::{Visitor, walk_block, walk_expr, walk_exprs, walk_stmt, walk_stmts};

use super::Parsed;
use super::methods::returns_string;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Constant,
    Function,
    Type,
    Variable,
}

struct Declared<'p, 's> {
    kind: Kind,
    typ: Option<(usize, &'p Expr<'s>)>,
    is_alias: bool,
}

impl Declared<'_, '_> {
    const fn new(kind: Kind) -> Self {
        Self {
            kind,
            typ: None,
            is_alias: false,
        }
    }
}

const fn value_kind(decl: &GenDecl<'_>) -> Kind {
    match decl.tok {
        Token::Const => Kind::Constant,
        _ => Kind::Variable,
    }
}

pub(super) struct Package<'p, 's> {
    declared: HashMap<&'s str, Declared<'p, 's>>,
    hidden_types: HashSet<&'s str>,
    error_receivers: Vec<Receiver<'s>>,
    methods: HashSet<(&'s str, &'s str)>,
}

#[derive(PartialEq, Eq)]
struct Receiver<'s> {
    name: &'s str,
    is_pointer: bool,
}

fn receiver<'s>(recv: &FieldList<'s>) -> Option<Receiver<'s>> {
    let mut typ = &recv.list.first()?.typ;
    let mut is_pointer = false;
    loop {
        typ = match typ {
            Expr::Paren(paren) => &paren.x,
            Expr::Star(star) => {
                is_pointer = true;
                &star.x
            }
            Expr::Index(index) => &index.x,
            Expr::IndexList(index) => &index.x,
            Expr::Ident(name) => {
                return Some(Receiver {
                    name: name.name,
                    is_pointer,
                });
            }
            _ => return None,
        };
    }
}

struct HiddenTypes<'n, 's>(&'n mut HashSet<&'s str>);

impl<'s> HiddenTypes<'_, 's> {
    fn hide<'a>(&mut self, names: impl IntoIterator<Item = &'a Expr<'s>>)
    where
        's: 'a,
    {
        self.0.extend(
            names
                .into_iter()
                .filter_map(Expr::as_ident)
                .map(|name| name.name),
        );
    }
}

impl<'a, 's: 'a> Visitor<'a, 's> for HiddenTypes<'_, 's> {
    fn stmt(&mut self, stmt: &'a Stmt<'s>) -> bool {
        if let Stmt::Decl(decl) = stmt {
            self.hide(decl.specs.iter().filter_map(|spec| match spec {
                Spec::Type(spec) => Some(&spec.name),
                _ => None,
            }));
        }
        true
    }
}

fn type_parameters<'a, 's>(decl: &'a Decl<'s>) -> Vec<&'a FieldList<'s>> {
    match decl {
        Decl::Func(decl) => decl.typ.type_params.iter().collect(),
        Decl::Gen(decl) => decl
            .specs
            .iter()
            .filter_map(|spec| match spec {
                Spec::Type(spec) => spec.type_params.as_ref(),
                _ => None,
            })
            .collect(),
    }
}

fn error_receiver<'s>(decl: &FuncDecl<'s>) -> Option<Receiver<'s>> {
    let is_error = decl.name.as_ident()?.name == "Error" && returns_string(&decl.typ);
    is_error
        .then_some(decl.recv.as_ref())
        .flatten()
        .and_then(receiver)
}

fn method<'s>(decl: &FuncDecl<'s>) -> Option<(&'s str, &'s str)> {
    let recv = receiver(decl.recv.as_ref()?)?;
    Some((recv.name, decl.name.as_ident()?.name))
}

impl<'p, 's> Package<'p, 's> {
    pub(super) fn new(files: &'p [Parsed<'s>]) -> Self {
        let mut declared = HashMap::new();
        let mut hidden_types = HashSet::new();
        let mut error_receivers = Vec::new();
        let mut methods = HashSet::new();
        let mut hidden = HiddenTypes(&mut hidden_types);
        for (file, source) in files.iter().enumerate() {
            for decl in &source.file.decls {
                crate::walk::walk_decl(&mut hidden, decl);
                for params in type_parameters(decl) {
                    hidden.hide(params.list.iter().flat_map(|field| field.names.iter()));
                }
                match decl {
                    Decl::Func(decl) if decl.recv.is_some() => {
                        error_receivers.extend(error_receiver(decl));
                        methods.extend(method(decl));
                    }
                    Decl::Func(decl) => {
                        if let Some(name) = decl.name.as_ident() {
                            let _ = declared.insert(name.name, Declared::new(Kind::Function));
                        }
                    }
                    Decl::Gen(decl) => declare_specs(decl, file, &mut declared),
                }
            }
        }
        Self {
            declared,
            hidden_types,
            error_receivers,
            methods,
        }
    }

    pub(super) fn lacks_member(&self, name: &str, member: &str) -> bool {
        let Some(declared) = self.declared.get(name) else {
            return false;
        };
        let fields = match (declared.kind, declared.typ) {
            (Kind::Function, _) => return true,
            (Kind::Type, Some((_, typ))) if !declared.is_alias => match typ {
                Expr::Struct(typ) => &*typ.fields.list,
                Expr::Interface(typ) => &*typ.methods.list,
                Expr::Array(_) | Expr::Chan(_) | Expr::Func(_) | Expr::Map(_) => &[],
                _ => return false,
            },
            _ => return false,
        };
        let mut names = fields.iter().flat_map(|field| field.names.iter());
        fields.iter().all(|field| !field.names.is_empty())
            && !names.any(|field| field.as_ident().is_some_and(|field| field.name == member))
            && !self.methods.contains(&(name, member))
    }

    pub(super) fn declared_type(&self, name: &str) -> Option<(usize, &'p Expr<'s>)> {
        if self.hidden_types.contains(name) {
            return None;
        }
        self.declared.get(name)?.typ
    }
}

fn declare_specs<'p, 's>(
    decl: &'p GenDecl<'s>,
    file: usize,
    declared: &mut HashMap<&'s str, Declared<'p, 's>>,
) {
    for spec in decl.specs.iter() {
        match spec {
            Spec::Import(_) => {}
            Spec::Value(spec) => {
                let names = spec.names.iter().filter_map(Expr::as_ident);
                declared.extend(names.map(|name| (name.name, Declared::new(value_kind(decl)))));
            }
            Spec::Type(spec) => {
                if let Some(name) = spec.name.as_ident() {
                    let declaration = Declared {
                        kind: Kind::Type,
                        typ: Some((file, &spec.typ)),
                        is_alias: spec.assign.is_valid(),
                    };
                    let _ = declared.insert(name.name, declaration);
                }
            }
        }
    }
}

#[derive(Default)]
struct Locals<'s> {
    kinds: HashMap<&'s str, Vec<Kind>>,
    log: Vec<&'s str>,
    uses: HashMap<Pos, Kind>,
}

impl<'s> Locals<'s> {
    fn declare(&mut self, name: &Expr<'s>, kind: Kind) {
        if let Expr::Ident(name) = name {
            self.kinds.entry(name.name).or_default().push(kind);
            self.log.push(name.name);
        }
    }

    fn declare_fields(&mut self, fields: &FieldList<'s>, kind: Kind) {
        for name in fields.list.iter().flat_map(|field| field.names.iter()) {
            self.declare(name, kind);
        }
    }

    fn in_scope(&mut self, walk: impl FnOnce(&mut Self)) {
        let mark = self.log.len();
        walk(self);
        for name in self.log.drain(mark..) {
            if let Some(kinds) = self.kinds.get_mut(name) {
                let _ = kinds.pop();
            }
        }
    }

    fn field_types(&mut self, fields: &FieldList<'s>) {
        walk_exprs(self, fields.list.iter().map(|field| &field.typ));
    }

    fn function(
        &mut self,
        recv: Option<&FieldList<'s>>,
        typ: &FuncType<'s>,
        body: Option<&Block<'s>>,
    ) {
        self.in_scope(|locals| {
            if let Some(recv) = recv {
                locals.receiver_types(recv);
            }
            if let Some(params) = &typ.type_params {
                locals.declare_fields(params, Kind::Type);
                locals.field_types(params);
            }
            let fields = || [&typ.params].into_iter().chain(typ.results.iter());
            for fields in fields() {
                locals.field_types(fields);
            }
            for fields in recv.into_iter().chain(fields()) {
                locals.declare_fields(fields, Kind::Variable);
            }
            if let Some(body) = body {
                walk_block(locals, body);
            }
        });
    }

    fn receiver_types(&mut self, recv: &FieldList<'s>) {
        for field in recv.list.iter() {
            let mut typ = &field.typ;
            while let Expr::Star(star) = typ {
                typ = &star.x;
            }
            match typ {
                Expr::Index(index) => self.declare(&index.index, Kind::Type),
                Expr::IndexList(index) => {
                    for index in index.indices.iter() {
                        self.declare(index, Kind::Type);
                    }
                }
                _ => {}
            }
            walk_expr(self, typ);
        }
    }

    fn specs(&mut self, decl: &GenDecl<'s>, is_local: bool) {
        for spec in decl.specs.iter() {
            match spec {
                Spec::Import(_) => {}
                Spec::Value(spec) => {
                    walk_exprs(self, spec.values.iter().chain(&spec.typ));
                    if is_local {
                        for name in spec.names.iter() {
                            self.declare(name, value_kind(decl));
                        }
                    }
                }
                Spec::Type(spec) => {
                    if is_local {
                        self.declare(&spec.name, Kind::Type);
                    }
                    self.in_scope(|locals| {
                        if let Some(params) = &spec.type_params {
                            locals.declare_fields(params, Kind::Type);
                            locals.field_types(params);
                        }
                        walk_expr(locals, &spec.typ);
                    });
                }
            }
        }
    }
}

impl<'a, 's: 'a> Visitor<'a, 's> for Locals<'s> {
    fn expr(&mut self, expr: &'a Expr<'s>) -> bool {
        match expr {
            Expr::Ident(ident) => {
                if let Some(kind) = self.kinds.get(ident.name).and_then(|kinds| kinds.last()) {
                    let _ = self.uses.insert(ident.pos, *kind);
                }
            }
            Expr::FuncLit(x) => self.function(None, &x.typ, Some(&x.body)),
            Expr::Func(x) => self.function(None, x, None),
            Expr::Struct(x) => self.field_types(&x.fields),
            Expr::Interface(x) => self.field_types(&x.methods),
            _ => return true,
        }
        false
    }

    fn stmt(&mut self, stmt: &'a Stmt<'s>) -> bool {
        match stmt {
            Stmt::Decl(decl) => self.specs(decl, true),
            Stmt::Labeled(x) => walk_stmt(self, &x.stmt),
            Stmt::Branch(_) => {}
            Stmt::Assign(x) => {
                walk_exprs(self, x.rhs.iter().chain(x.lhs.iter()));
                if x.tok == Token::Define {
                    for name in x.lhs.iter() {
                        self.declare(name, Kind::Variable);
                    }
                }
            }
            Stmt::Block(x) => self.in_scope(|locals| walk_block(locals, x)),
            Stmt::If(x) => self.in_scope(|locals| {
                walk_stmts(locals, &x.init);
                walk_expr(locals, &x.cond);
                locals.in_scope(|locals| walk_block(locals, &x.body));
                walk_stmts(locals, &x.otherwise);
            }),
            Stmt::Case(x) => {
                walk_exprs(self, x.list.iter());
                self.in_scope(|locals| walk_stmts(locals, x.body.iter()));
            }
            Stmt::Switch(x) => self.in_scope(|locals| {
                walk_stmts(locals, &x.init);
                walk_exprs(locals, &x.tag);
                walk_block(locals, &x.body);
            }),
            Stmt::TypeSwitch(x) => self.in_scope(|locals| {
                walk_stmts(locals, &x.init);
                walk_stmt(locals, &x.assign);
                walk_block(locals, &x.body);
            }),
            Stmt::Comm(x) => self.in_scope(|locals| {
                walk_stmts(locals, &x.comm);
                walk_stmts(locals, x.body.iter());
            }),
            Stmt::For(x) => self.in_scope(|locals| {
                walk_stmts(locals, &x.init);
                walk_exprs(locals, &x.cond);
                walk_stmts(locals, &x.post);
                locals.in_scope(|locals| walk_block(locals, &x.body));
            }),
            Stmt::Range(x) => self.in_scope(|locals| {
                walk_expr(locals, &x.x);
                let variables = || x.key.iter().chain(&x.value);
                walk_exprs(locals, variables());
                if x.tok == Token::Define {
                    for variable in variables() {
                        locals.declare(variable, Kind::Variable);
                    }
                }
                locals.in_scope(|locals| walk_block(locals, &x.body));
            }),
            _ => return true,
        }
        false
    }
}

pub(super) struct Names<'a, 'p, 's> {
    package: &'a Package<'p, 's>,
    local_uses: HashMap<Pos, Kind>,
    imports: HashMap<&'a str, &'a str>,
    has_dot_import: bool,
}

impl<'a, 'p, 's> Names<'a, 'p, 's> {
    pub(super) fn new(file: &'a File<'s>, package: &'a Package<'p, 's>) -> Self {
        let mut locals = Locals::default();
        let mut imports = HashMap::new();
        let mut has_dot_import = false;
        for decl in &file.decls {
            match decl {
                Decl::Func(decl) => {
                    locals.function(decl.recv.as_ref(), &decl.typ, decl.body.as_ref());
                }
                Decl::Gen(decl) => {
                    locals.specs(decl, false);
                    for spec in decl.specs.iter() {
                        let Spec::Import(spec) = spec else {
                            continue;
                        };
                        let path = spec.path.value.trim_matches(['"', '`']);
                        let name = match spec.local_name() {
                            "" => path.rsplit('/').next().unwrap_or(path),
                            name => name,
                        };
                        has_dot_import |= name == ".";
                        let _ = imports.insert(name, path);
                    }
                }
            }
        }
        Self {
            package,
            local_uses: locals.uses,
            imports,
            has_dot_import,
        }
    }

    pub(super) fn is_local(&self, ident: &Ident<'s>) -> bool {
        self.local_uses.contains_key(&ident.pos)
    }

    pub(super) fn is_predeclared(&self, ident: &Ident<'s>) -> bool {
        !self.is_local(ident)
            && !self.has_dot_import
            && !self.imports.contains_key(ident.name)
            && !self.package.declared.contains_key(ident.name)
    }

    pub(super) fn kind(&self, ident: &Ident<'s>) -> Option<Kind> {
        let declared = || Some(self.package.declared.get(ident.name)?.kind);
        self.local_uses.get(&ident.pos).copied().or_else(declared)
    }

    pub(super) fn callee<'e>(&self, call: &'e CallExpr<'s>) -> Option<(&'a str, &'e str)> {
        let fun = match call.fun.unparen() {
            Expr::Index(index) => index.x.unparen(),
            Expr::IndexList(index) => index.x.unparen(),
            fun => fun,
        };
        let Expr::Selector(selector) = fun else {
            return None;
        };
        let path = self.import(selector.x.as_ident()?)?;
        Some((path, selector.sel.name))
    }

    pub(super) fn import(&self, name: &Ident<'s>) -> Option<&'a str> {
        if self.is_local(name) {
            return None;
        }
        self.imports.get(name.name).copied()
    }

    pub(super) fn is_error_receiver(&self, recv: &FieldList<'s>) -> bool {
        receiver(recv).is_some_and(|recv| {
            self.package
                .error_receivers
                .iter()
                .any(|error| error.name == recv.name && (recv.is_pointer || !error.is_pointer))
        })
    }
}
