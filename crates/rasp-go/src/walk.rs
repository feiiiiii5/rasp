use crate::ast::{Block, Decl, Expr, FieldList, File, FuncType, GenDecl, Spec, Stmt};

pub trait Visitor<'a, 's> {
    fn expr(&mut self, _expr: &'a Expr<'s>) -> bool {
        true
    }

    fn leave_expr(&mut self, _expr: &'a Expr<'s>) {}

    fn stmt(&mut self, _stmt: &'a Stmt<'s>) -> bool {
        true
    }

    fn leave_stmt(&mut self, _stmt: &'a Stmt<'s>) {}
}

pub fn walk_exprs<'a, 's: 'a, V: Visitor<'a, 's>>(
    visitor: &mut V,
    exprs: impl IntoIterator<Item = &'a Expr<'s>>,
) {
    for expr in exprs {
        walk_expr(visitor, expr);
    }
}

pub fn walk_stmts<'a, 's: 'a, V: Visitor<'a, 's>>(
    visitor: &mut V,
    stmts: impl IntoIterator<Item = &'a Stmt<'s>>,
) {
    for stmt in stmts {
        walk_stmt(visitor, stmt);
    }
}

pub fn walk_fields<'a, 's: 'a, V: Visitor<'a, 's>>(visitor: &mut V, fields: &'a FieldList<'s>) {
    for field in fields.list.iter() {
        walk_exprs(visitor, field.names.iter());
        walk_expr(visitor, &field.typ);
    }
}

pub fn walk_func_type<'a, 's: 'a, V: Visitor<'a, 's>>(visitor: &mut V, typ: &'a FuncType<'s>) {
    for fields in typ
        .type_params
        .iter()
        .chain([&typ.params])
        .chain(&typ.results)
    {
        walk_fields(visitor, fields);
    }
}

pub fn walk_expr<'a, 's: 'a, V: Visitor<'a, 's>>(visitor: &mut V, expr: &'a Expr<'s>) {
    if !visitor.expr(expr) {
        return;
    }
    match expr {
        Expr::Ident(_) | Expr::BasicLit(_) => {}
        Expr::Ellipsis(x) => walk_exprs(visitor, &x.elt),
        Expr::FuncLit(x) => {
            walk_func_type(visitor, &x.typ);
            walk_stmts(visitor, x.body.list.iter());
        }
        Expr::CompositeLit(x) => walk_exprs(visitor, x.typ.iter().chain(x.elts.iter())),
        Expr::Paren(x) => walk_expr(visitor, &x.x),
        Expr::Selector(x) => walk_expr(visitor, &x.x),
        Expr::Index(x) => walk_exprs(visitor, [&x.x, &x.index]),
        Expr::IndexList(x) => walk_exprs(visitor, [&x.x].into_iter().chain(x.indices.iter())),
        Expr::Slice(x) => walk_exprs(
            visitor,
            [&x.x]
                .into_iter()
                .chain(&x.low)
                .chain(&x.high)
                .chain(&x.max),
        ),
        Expr::TypeAssert(x) => walk_exprs(visitor, [&x.x].into_iter().chain(&x.typ)),
        Expr::Call(x) => walk_exprs(visitor, [&x.fun].into_iter().chain(x.args.iter())),
        Expr::Star(x) => walk_expr(visitor, &x.x),
        Expr::Unary(x) => walk_expr(visitor, &x.x),
        Expr::Binary(x) => walk_exprs(visitor, [&x.x, &x.y]),
        Expr::KeyValue(x) => walk_exprs(visitor, [&x.key, &x.value]),
        Expr::Array(x) => walk_exprs(visitor, x.len.iter().chain([&x.elt])),
        Expr::Struct(x) => walk_fields(visitor, &x.fields),
        Expr::Func(x) => walk_func_type(visitor, x),
        Expr::Interface(x) => walk_fields(visitor, &x.methods),
        Expr::Map(x) => walk_exprs(visitor, [&x.key, &x.value]),
        Expr::Chan(x) => walk_expr(visitor, &x.value),
    }
    visitor.leave_expr(expr);
}

pub fn walk_block<'a, 's: 'a, V: Visitor<'a, 's>>(visitor: &mut V, block: &'a Block<'s>) {
    walk_stmts(visitor, block.list.iter());
}

pub fn walk_stmt<'a, 's: 'a, V: Visitor<'a, 's>>(visitor: &mut V, stmt: &'a Stmt<'s>) {
    if !visitor.stmt(stmt) {
        return;
    }
    match stmt {
        Stmt::Decl(s) => walk_gen_decl(visitor, s),
        Stmt::Empty(_) => {}
        Stmt::Labeled(s) => {
            walk_expr(visitor, &s.label);
            walk_stmt(visitor, &s.stmt);
        }
        Stmt::Expr(s) => walk_expr(visitor, s),
        Stmt::Send(s) => walk_exprs(visitor, [&s.chan, &s.value]),
        Stmt::IncDec(s) => walk_expr(visitor, &s.x),
        Stmt::Assign(s) => walk_exprs(visitor, s.lhs.iter().chain(s.rhs.iter())),
        Stmt::Go(s) | Stmt::Defer(s) => walk_expr(visitor, &s.call),
        Stmt::Return(s) => walk_exprs(visitor, s.results.iter()),
        Stmt::Branch(s) => walk_exprs(visitor, &s.label),
        Stmt::Block(s) => walk_block(visitor, s),
        Stmt::If(s) => {
            walk_stmts(visitor, &s.init);
            walk_expr(visitor, &s.cond);
            walk_block(visitor, &s.body);
            walk_stmts(visitor, &s.otherwise);
        }
        Stmt::Case(s) => {
            walk_exprs(visitor, s.list.iter());
            walk_stmts(visitor, s.body.iter());
        }
        Stmt::Switch(s) => {
            walk_stmts(visitor, &s.init);
            walk_exprs(visitor, &s.tag);
            walk_block(visitor, &s.body);
        }
        Stmt::TypeSwitch(s) => {
            walk_stmts(visitor, &s.init);
            walk_stmt(visitor, &s.assign);
            walk_block(visitor, &s.body);
        }
        Stmt::Comm(s) => {
            walk_stmts(visitor, &s.comm);
            walk_stmts(visitor, s.body.iter());
        }
        Stmt::Select(s) => walk_block(visitor, &s.body),
        Stmt::For(s) => {
            walk_stmts(visitor, &s.init);
            walk_exprs(visitor, &s.cond);
            walk_stmts(visitor, &s.post);
            walk_block(visitor, &s.body);
        }
        Stmt::Range(s) => {
            walk_exprs(visitor, s.key.iter().chain(&s.value).chain([&s.x]));
            walk_block(visitor, &s.body);
        }
    }
    visitor.leave_stmt(stmt);
}

pub fn walk_gen_decl<'a, 's: 'a, V: Visitor<'a, 's>>(visitor: &mut V, decl: &'a GenDecl<'s>) {
    for spec in decl.specs.iter() {
        match spec {
            Spec::Import(s) => walk_exprs(visitor, &s.name),
            Spec::Value(s) => {
                walk_exprs(visitor, s.names.iter().chain(&s.typ).chain(s.values.iter()));
            }
            Spec::Type(s) => {
                walk_expr(visitor, &s.name);
                if let Some(params) = &s.type_params {
                    walk_fields(visitor, params);
                }
                walk_expr(visitor, &s.typ);
            }
        }
    }
}

pub fn walk_decl<'a, 's: 'a, V: Visitor<'a, 's>>(visitor: &mut V, decl: &'a Decl<'s>) {
    match decl {
        Decl::Gen(d) => walk_gen_decl(visitor, d),
        Decl::Func(d) => {
            if let Some(recv) = &d.recv {
                walk_fields(visitor, recv);
            }
            walk_expr(visitor, &d.name);
            walk_func_type(visitor, &d.typ);
            if let Some(body) = &d.body {
                walk_block(visitor, body);
            }
        }
    }
}

pub fn walk_file<'a, 's: 'a, V: Visitor<'a, 's>>(visitor: &mut V, file: &'a File<'s>) {
    for decl in &file.decls {
        walk_decl(visitor, decl);
    }
}
