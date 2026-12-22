use std::collections::{HashMap, HashSet};

use crate::ast::{AssignStmt, BinaryExpr, CallExpr, Expr, Stmt};
use crate::token::Token;
use crate::walk::{Visitor, walk_expr, walk_file};

use super::Report;
use super::names::{Kind, Names};

const PURE_FUNCTIONS: [&str; 9] = [
    "cap", "complex", "imag", "len", "make", "max", "min", "new", "real",
];

const PREDECLARED_TYPES: [&str; 22] = [
    "any",
    "bool",
    "byte",
    "comparable",
    "complex128",
    "complex64",
    "error",
    "float32",
    "float64",
    "int",
    "int16",
    "int32",
    "int64",
    "int8",
    "rune",
    "string",
    "uint",
    "uint16",
    "uint32",
    "uint64",
    "uint8",
    "uintptr",
];

const fn is_type_syntax(expr: &Expr<'_>) -> bool {
    matches!(
        expr,
        Expr::Array(_)
            | Expr::Struct(_)
            | Expr::Chan(_)
            | Expr::Func(_)
            | Expr::Map(_)
            | Expr::Interface(_)
    )
}

struct Effects<'n, 'a, 'p, 's> {
    names: &'n Names<'a, 'p, 's>,
    found: bool,
}

impl<'s> Effects<'_, '_, '_, 's> {
    fn is_type(&self, expr: &Expr<'s>) -> bool {
        match expr.unparen() {
            Expr::Ident(ident) => match self.names.kind(ident) {
                Some(kind) => kind == Kind::Type,
                None => self.names.is_predeclared(ident) && PREDECLARED_TYPES.contains(&ident.name),
            },
            Expr::Star(star) => self.is_type(&star.x),
            expr => is_type_syntax(expr),
        }
    }

    fn is_pure_call(&self, call: &CallExpr<'s>) -> bool {
        self.is_type(&call.fun)
            || call.fun.unparen().as_ident().is_some_and(|fun| {
                self.names.is_predeclared(fun) && PURE_FUNCTIONS.contains(&fun.name)
            })
    }
}

impl<'e, 's: 'e> Visitor<'e, 's> for Effects<'_, '_, '_, 's> {
    fn expr(&mut self, expr: &'e Expr<'s>) -> bool {
        match expr {
            Expr::FuncLit(_) => return false,
            Expr::Unary(x) => self.found |= x.op == Token::Arrow,
            Expr::Call(x) => self.found |= !self.is_pure_call(x),
            _ if is_type_syntax(expr) => return false,
            _ => {}
        }
        !self.found
    }
}

struct Operands<'r, 'a, 'p, 's> {
    names: &'r Names<'a, 'p, 's>,
    report: &'r mut Report<'a, 's>,
    seen: HashSet<usize>,
}

fn address(expr: &BinaryExpr<'_>) -> usize {
    std::ptr::from_ref(expr).addr()
}

impl<'s> Operands<'_, '_, '_, 's> {
    fn has_effects(&self, expr: &Expr<'s>) -> bool {
        let mut effects = Effects {
            names: self.names,
            found: false,
        };
        walk_expr(&mut effects, expr);
        effects.found
    }

    fn is_constant(&self, expr: &Expr<'s>) -> bool {
        match expr.unparen() {
            Expr::BasicLit(_) => true,
            Expr::Ident(ident) => match self.names.kind(ident) {
                Some(kind) => kind == Kind::Constant,
                None => matches!(ident.name, "true" | "false") && self.names.is_predeclared(ident),
            },
            Expr::Unary(x) => !matches!(x.op, Token::And | Token::Arrow) && self.is_constant(&x.x),
            Expr::Binary(x) => self.is_constant(&x.x) && self.is_constant(&x.y),
            _ => false,
        }
    }

    fn assignment(&mut self, assign: &AssignStmt<'s>) {
        if assign.tok != Token::Assign || assign.lhs.len() != assign.rhs.len() {
            return;
        }
        let mut repeated = Vec::new();
        for (target, value) in assign.lhs.iter().zip(assign.rhs.iter()) {
            if std::mem::discriminant(target) != std::mem::discriminant(value)
                || matches!(target.unparen(), Expr::Index(_))
                || self.has_effects(target)
                || self.has_effects(value)
            {
                continue;
            }
            let printed = self.report.print(target);
            if printed == self.report.print(value) {
                repeated.push(printed);
            }
        }
        if let (false, Some(first)) = (repeated.is_empty(), assign.lhs.first()) {
            let message = format!("self-assignment of {}", repeated.join(", "));
            self.report.add("assign", first.pos(), message);
        }
    }

    fn is_nil(&self, expr: &Expr<'s>) -> bool {
        matches!(expr.unparen(), Expr::Ident(ident)
            if ident.name == "nil" && self.names.is_predeclared(ident))
    }

    fn nil_comparison(&mut self, comparison: &BinaryExpr<'s>) {
        let compared = if self.is_nil(&comparison.x) {
            &comparison.y
        } else if self.is_nil(&comparison.y) {
            &comparison.x
        } else {
            return;
        };
        let function = match compared.unparen() {
            Expr::Index(index) => &index.x,
            Expr::IndexList(index) => &index.x,
            compared => compared,
        };
        if let Expr::Ident(function) = function
            && self.names.kind(function) == Some(Kind::Function)
        {
            let message = format!(
                "comparison of function {} {} nil is always {}",
                function.name,
                comparison.op.as_str(),
                comparison.op == Token::Neq
            );
            self.report.add("nilfunc", comparison.start, message);
        }
    }

    fn split<'e>(&mut self, expr: &'e Expr<'s>, op: Token, operands: &mut Vec<&'e Expr<'s>>) {
        let mut expr = expr;
        loop {
            expr = expr.unparen();
            let Expr::Binary(binary) = expr else {
                break;
            };
            if binary.op != op {
                break;
            }
            let _ = self.seen.insert(address(binary));
            self.split(&binary.y, op, operands);
            expr = &binary.x;
        }
        operands.push(expr);
    }

    fn condition(&mut self, expr: &Expr<'s>, op: Token) {
        let mut operands = Vec::new();
        self.split(expr, op, &mut operands);
        let mut start = 0;
        for end in 0..=operands.len() {
            if end == operands.len() || self.has_effects(operands[end]) {
                if end - start > 1 {
                    self.redundant(&operands[start..end], op);
                    self.suspect(&operands[start..end], op);
                }
                start = end + 1;
            }
        }
    }

    fn redundant(&mut self, operands: &[&Expr<'s>], op: Token) {
        let mut seen = HashSet::new();
        for operand in operands {
            let printed = self.report.print(operand);
            if seen.contains(&printed) {
                let message = format!(
                    "redundant {}: {printed} {} {printed}",
                    op_name(op),
                    op.as_str()
                );
                self.report.add("bools", operand.pos(), message);
            } else {
                let _ = seen.insert(printed);
            }
        }
    }

    fn suspect(&mut self, operands: &[&Expr<'s>], op: Token) {
        let wrong_test = if op == Token::LOr {
            Token::Neq
        } else {
            Token::Eql
        };
        let mut seen = HashMap::new();
        for operand in operands {
            let Expr::Binary(test) = operand else {
                continue;
            };
            if test.op != wrong_test {
                continue;
            }
            let compared = if self.is_constant(&test.y) {
                &test.x
            } else if self.is_constant(&test.x) && self.is_variable(&test.y) {
                &test.y
            } else {
                continue;
            };
            let compared = self.report.print(compared);
            let printed = self.report.print(operand);
            match seen.get(&compared) {
                Some(previous) if *previous != printed => {
                    let message = format!(
                        "suspect {}: {printed} {} {previous}",
                        op_name(op),
                        op.as_str()
                    );
                    self.report.add("bools", operand.pos(), message);
                }
                Some(_) => {}
                None => {
                    let _ = seen.insert(compared, printed);
                }
            }
        }
    }

    fn is_variable(&self, expr: &Expr<'s>) -> bool {
        match expr.unparen() {
            Expr::Ident(ident) => self.names.kind(ident) == Some(Kind::Variable),
            expr => matches!(expr, Expr::Index(_) | Expr::Star(_)),
        }
    }
}

fn op_name(op: Token) -> &'static str {
    if op == Token::LOr { "or" } else { "and" }
}

impl<'e, 's: 'e> Visitor<'e, 's> for Operands<'_, '_, '_, 's> {
    fn expr(&mut self, expr: &'e Expr<'s>) -> bool {
        if let Expr::Binary(binary) = expr {
            match binary.op {
                Token::LOr | Token::LAnd if !self.seen.contains(&address(binary)) => {
                    self.condition(expr, binary.op);
                }
                Token::Eql | Token::Neq => self.nil_comparison(binary),
                _ => {}
            }
        }
        true
    }

    fn stmt(&mut self, stmt: &'e Stmt<'s>) -> bool {
        if let Stmt::Assign(assign) = stmt {
            self.assignment(assign);
        }
        true
    }
}

pub(super) fn check<'a, 's>(names: &Names<'a, '_, 's>, report: &mut Report<'a, 's>) {
    let source = report.source;
    let mut operands = Operands {
        names,
        report,
        seen: HashSet::new(),
    };
    walk_file(&mut operands, &source.file);
}
