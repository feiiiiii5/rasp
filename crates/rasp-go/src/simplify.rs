use std::mem;

use crate::ast::{
    CompositeLit, Decl, Expr, Field, FieldList, File, FuncType, GenDecl, RangeStmt, SliceExpr,
    Spec, Stmt,
};
use crate::token::Token;

fn is_blank(expr: Option<&Expr<'_>>) -> bool {
    matches!(expr, Some(Expr::Ident(ident)) if ident.name == "_")
}

fn is_empty_group(file: &File<'_>, decl: &GenDecl<'_>) -> bool {
    decl.doc.is_none()
        && decl.specs.is_empty()
        && !file
            .comments
            .iter()
            .any(|group| decl.pos <= group.pos() && group.end() <= decl.end())
}

pub(crate) fn simplify(file: &mut File<'_>) {
    let keep: Vec<bool> = file
        .decls
        .iter()
        .map(|decl| !matches!(decl, Decl::Gen(decl) if is_empty_group(file, decl)))
        .collect();
    let mut keep = keep.into_iter();
    file.decls.retain(|_| keep.next().unwrap_or(true));
    for decl in &mut file.decls {
        match decl {
            Decl::Gen(decl) => gen_decl(decl),
            Decl::Func(decl) => {
                decl.recv.iter_mut().for_each(field_list);
                func_type(&mut decl.typ);
                if let Some(body) = &mut decl.body {
                    stmts(&mut body.list);
                }
            }
        }
    }
}

fn gen_decl(decl: &mut GenDecl<'_>) {
    for spec in &mut decl.specs {
        match spec {
            Spec::Import(_) => {}
            Spec::Value(spec) => {
                exprs(&mut spec.typ);
                exprs(&mut spec.values);
            }
            Spec::Type(spec) => {
                spec.type_params.iter_mut().for_each(field_list);
                expr(&mut spec.typ);
            }
        }
    }
}

fn field_list(fields: &mut FieldList<'_>) {
    for field in &mut fields.list {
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
            stmts(&mut x.body.list);
        }
        Expr::CompositeLit(x) => composite_lit(x),
        Expr::Paren(x) => expr(&mut x.x),
        Expr::Selector(x) => expr(&mut x.x),
        Expr::Index(x) => exprs([&mut x.x, &mut x.index]),
        Expr::IndexList(x) => {
            expr(&mut x.x);
            exprs(&mut x.indices);
        }
        Expr::Slice(x) => slice(x),
        Expr::TypeAssert(x) => {
            expr(&mut x.x);
            exprs(&mut x.typ);
        }
        Expr::Call(x) => {
            expr(&mut x.fun);
            exprs(&mut x.args);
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
        exprs(&mut x.elts);
        return;
    };
    for element in &mut x.elts {
        if let Expr::KeyValue(pair) = element {
            if let Some(key_type) = key_type {
                literal(key_type, &mut pair.key);
            }
            literal(value_type, &mut pair.value);
        } else {
            literal(value_type, element);
        }
    }
}

fn literal(typ: &Expr<'_>, x: &mut Expr<'_>) {
    expr(x);
    let mut unwrapped = None;
    match x {
        Expr::CompositeLit(inner) => {
            if inner.typ.as_ref().is_some_and(|own| same_type(typ, own)) {
                inner.typ = None;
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
                inner.typ = None;
                unwrapped = Some(mem::replace(
                    &mut address.x,
                    Expr::Ident(crate::ast::Ident {
                        pos: address.op_pos,
                        name: "",
                    }),
                ));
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
        && let [Expr::Ident(arg)] = call.args.as_slice()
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
    stmts(&mut s.body.list);
}

fn stmts<'e, 's: 'e>(list: impl IntoIterator<Item = &'e mut Stmt<'s>>) {
    list.into_iter().for_each(stmt);
}

fn stmt(stmt_node: &mut Stmt<'_>) {
    match stmt_node {
        Stmt::Decl(s) => gen_decl(s),
        Stmt::Empty { .. } | Stmt::Branch(_) => {}
        Stmt::Labeled(s) => stmt(&mut s.stmt),
        Stmt::Expr(s) => expr(s),
        Stmt::Send(s) => exprs([&mut s.chan, &mut s.value]),
        Stmt::IncDec(s) => expr(&mut s.x),
        Stmt::Assign(s) => exprs(s.lhs.iter_mut().chain(&mut s.rhs)),
        Stmt::Go(s) | Stmt::Defer(s) => expr(&mut s.call),
        Stmt::Return(s) => exprs(&mut s.results),
        Stmt::Block(s) => stmts(&mut s.list),
        Stmt::If(s) => {
            stmts(&mut s.init);
            expr(&mut s.cond);
            stmts(&mut s.body.list);
            stmts(&mut s.otherwise);
        }
        Stmt::Case(s) => {
            exprs(&mut s.list);
            stmts(&mut s.body);
        }
        Stmt::Switch(s) => {
            stmts(&mut s.init);
            exprs(&mut s.tag);
            stmts(&mut s.body.list);
        }
        Stmt::TypeSwitch(s) => {
            stmts(s.init.iter_mut().chain([&mut s.assign]));
            stmts(&mut s.body.list);
        }
        Stmt::Comm(s) => stmts(s.comm.iter_mut().chain(&mut s.body)),
        Stmt::Select(s) => stmts(&mut s.body.list),
        Stmt::For(s) => {
            stmts(&mut s.init);
            exprs(&mut s.cond);
            stmts(s.post.iter_mut().chain(&mut s.body.list));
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
    same_list(&a.names, &b.names)
        && same_type(&a.typ, &b.typ)
        && match (&a.tag, &b.tag) {
            (None, None) => true,
            (Some(a), Some(b)) => a.value == b.value,
            _ => false,
        }
}

fn same_fields(a: &FieldList<'_>, b: &FieldList<'_>) -> bool {
    a.list.len() == b.list.len() && a.list.iter().zip(&b.list).all(|(a, b)| same_field(a, b))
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
            same_type(&a.x, &b.x) && same_list(&a.indices, &b.indices)
        }
        (Expr::Star(a), Expr::Star(b)) => same_type(&a.x, &b.x),
        (Expr::Unary(a), Expr::Unary(b)) => a.op == b.op && same_type(&a.x, &b.x),
        (Expr::Binary(a), Expr::Binary(b)) => {
            a.op == b.op && same_type(&a.x, &b.x) && same_type(&a.y, &b.y)
        }
        (Expr::Call(a), Expr::Call(b)) => {
            same_type(&a.fun, &b.fun)
                && a.ellipsis.is_valid() == b.ellipsis.is_valid()
                && same_list(&a.args, &b.args)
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
