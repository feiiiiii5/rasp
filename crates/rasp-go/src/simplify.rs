use crate::ast::{
    CommentGroup, CompositeLit, Decl, Expr, Field, FieldList, FuncType, GenDecl, RangeStmt,
    SliceExpr, Spec, Stmt,
};
use crate::source::Pos;
use crate::token::Token;

fn is_blank(expr: Option<&Expr<'_>>) -> bool {
    matches!(expr, Some(Expr::Ident(ident)) if ident.name == "_")
}

fn is_undocumented_empty_group(decl: &Decl<'_>) -> bool {
    matches!(decl, Decl::Gen(decl) if decl.doc.is_none() && decl.specs.is_empty())
}

pub(crate) fn drop_empty_groups(decls: &mut Vec<Decl<'_>>, comments: &[CommentGroup<'_>]) {
    if !decls.iter().any(is_undocumented_empty_group) {
        return;
    }
    let mut spans: Vec<(Pos, Pos)> = comments
        .iter()
        .map(|group| (group.pos(), group.end()))
        .collect();
    spans.sort_unstable();
    decls.retain(|decl| {
        let (start, end) = (decl.pos(), decl.end());
        !is_undocumented_empty_group(decl)
            || spans[spans.partition_point(|span| span.0 < start)..]
                .iter()
                .take_while(|span| span.0 <= end)
                .any(|span| span.1 <= end)
    });
}

pub(crate) fn is_empty_group(decl: &Decl<'_>, comments: &[CommentGroup<'_>]) -> bool {
    is_undocumented_empty_group(decl)
        && !comments
            .iter()
            .any(|group| group.pos() >= decl.pos() && group.end() <= decl.end())
}

pub(crate) fn simplify(decl: &mut Decl<'_>) {
    match decl {
        Decl::Gen(decl) => gen_decl(decl),
        Decl::Func(decl) => {
            decl.recv.iter_mut().for_each(field_list);
            func_type(&mut decl.typ);
            if let Some(body) = &mut decl.body {
                stmts(body.list.iter_mut());
            }
        }
    }
}

fn gen_decl(decl: &mut GenDecl<'_>) {
    for spec in decl.specs.iter_mut() {
        match spec {
            Spec::Import(_) => {}
            Spec::Value(spec) => {
                exprs(&mut spec.typ);
                exprs(spec.values.iter_mut());
            }
            Spec::Type(spec) => {
                spec.type_params.iter_mut().for_each(field_list);
                expr(&mut spec.typ);
            }
        }
    }
}

fn field_list(fields: &mut FieldList<'_>) {
    for field in fields.list.iter_mut() {
        expr(&mut field.typ);
    }
}

fn func_type(typ: &mut FuncType<'_>) {
    typ.type_params.iter_mut().for_each(field_list);
    field_list(&mut typ.params);
    typ.results.iter_mut().for_each(field_list);
}

fn exprs<'e, 's: 'e>(list: impl IntoIterator<Item = &'e mut Expr<'s>>) {
    list.into_iter().for_each(expr);
}

fn expr(x: &mut Expr<'_>) {
    match x {
        Expr::Ident(_) | Expr::BasicLit(_) => {}
        Expr::Ellipsis(x) => exprs(&mut x.elt),
        Expr::FuncLit(x) => {
            func_type(&mut x.typ);
            stmts(x.body.list.iter_mut());
        }
        Expr::CompositeLit(x) => composite_lit(x),
        Expr::Paren(x) => expr(&mut x.x),
        Expr::Selector(x) => expr(&mut x.x),
        Expr::Index(x) => exprs([&mut x.x, &mut x.index]),
        Expr::IndexList(x) => {
            expr(&mut x.x);
            exprs(x.indices.iter_mut());
        }
        Expr::Slice(x) => slice(x),
        Expr::TypeAssert(x) => {
            expr(&mut x.x);
            exprs(&mut x.typ);
        }
        Expr::Call(x) => {
            expr(&mut x.fun);
            exprs(x.args.iter_mut());
        }
        Expr::Star(x) => expr(&mut x.x),
        Expr::Unary(x) => expr(&mut x.x),
        Expr::Binary(x) => exprs([&mut x.x, &mut x.y]),
        Expr::KeyValue(x) => exprs([&mut x.key, &mut x.value]),
        Expr::Array(x) => {
            exprs(&mut x.len);
            expr(&mut x.elt);
        }
        Expr::Struct(x) => field_list(&mut x.fields),
        Expr::Func(x) => func_type(x),
        Expr::Interface(x) => field_list(&mut x.methods),
        Expr::Map(x) => exprs([&mut x.key, &mut x.value]),
        Expr::Chan(x) => expr(&mut x.value),
    }
}

fn composite_lit(x: &mut CompositeLit<'_>) {
    let types = match &x.typ {
        Some(Expr::Array(typ)) => Some((None, &typ.elt)),
        Some(Expr::Map(typ)) => Some((Some(&typ.key), &typ.value)),
        _ => None,
    };
    let Some((key_type, value_type)) = types else {
        exprs(&mut x.typ);
        exprs(x.elts.iter_mut());
        return;
    };
    for element in x.elts.iter_mut() {
        if let Expr::KeyValue(pair) = element {
            if let Some(key_type) = key_type {
                literal(key_type, &mut pair.key);
                pair.start = pair.key.pos();
            }
            literal(value_type, &mut pair.value);
        } else {
            literal(value_type, element);
        }
    }
}

const fn drop_type(literal: &mut CompositeLit<'_>) {
    literal.typ = None;
    literal.start = literal.lbrace;
}

fn literal(typ: &Expr<'_>, x: &mut Expr<'_>) {
    expr(x);
    let mut unwrapped = None;
    match x {
        Expr::CompositeLit(inner) => {
            if inner.typ.as_ref().is_some_and(|own| same_type(typ, own)) {
                drop_type(inner);
            }
        }
        Expr::Unary(address) if address.op == Token::And => {
            if let Expr::Star(pointer) = typ
                && let Expr::CompositeLit(inner) = &mut address.x
                && inner
                    .typ
                    .as_ref()
                    .is_some_and(|own| same_type(&pointer.x, own))
            {
                drop_type(inner);
                unwrapped = Some(address.x.take());
            }
        }
        _ => {}
    }
    if let Some(inner) = unwrapped {
        *x = inner;
    }
}

fn slice(x: &mut SliceExpr<'_>) {
    if x.max.is_none()
        && let Expr::Ident(name) = &x.x
        && let Some(Expr::Call(call)) = &x.high
        && let [Expr::Ident(arg)] = &*call.args
        && !call.ellipsis.is_valid()
        && matches!(&call.fun, Expr::Ident(fun) if fun.name == "len")
        && arg.name == name.name
    {
        x.high = None;
    }
    expr(&mut x.x);
    exprs(x.low.iter_mut().chain(&mut x.high).chain(&mut x.max));
}

fn range(s: &mut RangeStmt<'_>) {
    if is_blank(s.value.as_ref()) {
        s.value = None;
    }
    if is_blank(s.key.as_ref()) && s.value.is_none() {
        s.key = None;
    }
    exprs(s.key.iter_mut().chain(&mut s.value));
    expr(&mut s.x);
    stmts(s.body.list.iter_mut());
}

fn stmts<'e, 's: 'e>(list: impl IntoIterator<Item = &'e mut Stmt<'s>>) {
    list.into_iter().for_each(stmt);
}

fn stmt(stmt_node: &mut Stmt<'_>) {
    match stmt_node {
        Stmt::Decl(s) => gen_decl(s),
        Stmt::Empty(_) | Stmt::Branch(_) => {}
        Stmt::Labeled(s) => stmt(&mut s.stmt),
        Stmt::Expr(s) => expr(s),
        Stmt::Send(s) => exprs([&mut s.chan, &mut s.value]),
        Stmt::IncDec(s) => expr(&mut s.x),
        Stmt::Assign(s) => exprs(s.lhs.iter_mut().chain(s.rhs.iter_mut())),
        Stmt::Go(s) | Stmt::Defer(s) => expr(&mut s.call),
        Stmt::Return(s) => exprs(s.results.iter_mut()),
        Stmt::Block(s) => stmts(s.list.iter_mut()),
        Stmt::If(s) => {
            stmts(&mut s.init);
            expr(&mut s.cond);
            stmts(s.body.list.iter_mut());
            stmts(&mut s.otherwise);
        }
        Stmt::Case(s) => {
            exprs(s.list.iter_mut());
            stmts(s.body.iter_mut());
        }
        Stmt::Switch(s) => {
            stmts(&mut s.init);
            exprs(&mut s.tag);
            stmts(s.body.list.iter_mut());
        }
        Stmt::TypeSwitch(s) => {
            stmts(s.init.iter_mut().chain([&mut s.assign]));
            stmts(s.body.list.iter_mut());
        }
        Stmt::Comm(s) => stmts(s.comm.iter_mut().chain(s.body.iter_mut())),
        Stmt::Select(s) => stmts(s.body.list.iter_mut()),
        Stmt::For(s) => {
            stmts(&mut s.init);
            exprs(&mut s.cond);
            stmts(s.post.iter_mut().chain(s.body.list.iter_mut()));
        }
        Stmt::Range(s) => range(s),
    }
}

fn same_option(a: Option<&Expr<'_>>, b: Option<&Expr<'_>>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => same_type(a, b),
        _ => false,
    }
}

fn same_list(a: &[Expr<'_>], b: &[Expr<'_>]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same_type(a, b))
}

fn same_field(a: &Field<'_>, b: &Field<'_>) -> bool {
    same_list(a.names, b.names)
        && same_type(&a.typ, &b.typ)
        && match (&a.tag, &b.tag) {
            (None, None) => true,
            (Some(a), Some(b)) => a.value == b.value,
            _ => false,
        }
}

fn same_fields(a: &FieldList<'_>, b: &FieldList<'_>) -> bool {
    a.list.len() == b.list.len()
        && a.list
            .iter()
            .zip(b.list.iter())
            .all(|(a, b)| same_field(a, b))
}

fn same_func(a: &FuncType<'_>, b: &FuncType<'_>) -> bool {
    let results = match (&a.results, &b.results) {
        (None, None) => true,
        (Some(a), Some(b)) => same_fields(a, b),
        _ => false,
    };
    results && same_fields(&a.params, &b.params)
}

fn same_type(a: &Expr<'_>, b: &Expr<'_>) -> bool {
    match (a, b) {
        (Expr::Ident(a), Expr::Ident(b)) => a.name == b.name,
        (Expr::BasicLit(a), Expr::BasicLit(b)) => a.kind == b.kind && a.value == b.value,
        (Expr::Ellipsis(a), Expr::Ellipsis(b)) => same_option(a.elt.as_ref(), b.elt.as_ref()),
        (Expr::Paren(a), Expr::Paren(b)) => same_type(&a.x, &b.x),
        (Expr::Selector(a), Expr::Selector(b)) => a.sel.name == b.sel.name && same_type(&a.x, &b.x),
        (Expr::Index(a), Expr::Index(b)) => same_type(&a.x, &b.x) && same_type(&a.index, &b.index),
        (Expr::IndexList(a), Expr::IndexList(b)) => {
            same_type(&a.x, &b.x) && same_list(a.indices, b.indices)
        }
        (Expr::Star(a), Expr::Star(b)) => same_type(&a.x, &b.x),
        (Expr::Unary(a), Expr::Unary(b)) => a.op == b.op && same_type(&a.x, &b.x),
        (Expr::Binary(a), Expr::Binary(b)) => {
            a.op == b.op && same_type(&a.x, &b.x) && same_type(&a.y, &b.y)
        }
        (Expr::Call(a), Expr::Call(b)) => {
            same_type(&a.fun, &b.fun)
                && a.ellipsis.is_valid() == b.ellipsis.is_valid()
                && same_list(a.args, b.args)
        }
        (Expr::Array(a), Expr::Array(b)) => {
            same_option(a.len.as_ref(), b.len.as_ref()) && same_type(&a.elt, &b.elt)
        }
        (Expr::Struct(a), Expr::Struct(b)) => same_fields(&a.fields, &b.fields),
        (Expr::Func(a), Expr::Func(b)) => same_func(a, b),
        (Expr::Interface(a), Expr::Interface(b)) => same_fields(&a.methods, &b.methods),
        (Expr::Map(a), Expr::Map(b)) => same_type(&a.key, &b.key) && same_type(&a.value, &b.value),
        (Expr::Chan(a), Expr::Chan(b)) => a.dir == b.dir && same_type(&a.value, &b.value),
        _ => false,
    }
}
