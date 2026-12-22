use crate::ast::{CallExpr, Expr, Stmt};
use crate::token::Token;
use crate::walk::{Visitor, walk_expr, walk_file};

use super::Report;
use super::names::Names;

const ATOMIC_ADDS: [&str; 5] = [
    "AddInt32",
    "AddInt64",
    "AddUint32",
    "AddUint64",
    "AddUintptr",
];

fn must_use_result(package: &str, name: &str) -> bool {
    match package {
        "context" => matches!(
            name,
            "WithCancel" | "WithDeadline" | "WithTimeout" | "WithValue"
        ),
        "errors" => name == "New",
        "fmt" => matches!(
            name,
            "Append" | "Appendf" | "Appendln" | "Errorf" | "Sprint" | "Sprintf" | "Sprintln"
        ),
        "maps" => matches!(
            name,
            "All" | "Clone" | "Collect" | "Equal" | "EqualFunc" | "Keys" | "Values"
        ),
        "slices" => matches!(
            name,
            "All"
                | "AppendSeq"
                | "Backward"
                | "BinarySearch"
                | "BinarySearchFunc"
                | "Chunk"
                | "Clip"
                | "Clone"
                | "Collect"
                | "Compact"
                | "CompactFunc"
                | "Compare"
                | "CompareFunc"
                | "Concat"
                | "Contains"
                | "ContainsFunc"
                | "Delete"
                | "DeleteFunc"
                | "Equal"
                | "EqualFunc"
                | "Grow"
                | "Index"
                | "IndexFunc"
                | "Insert"
                | "IsSorted"
                | "IsSortedFunc"
                | "Max"
                | "MaxFunc"
                | "Min"
                | "MinFunc"
                | "Repeat"
                | "Replace"
                | "Sorted"
                | "SortedFunc"
                | "SortedStableFunc"
                | "Values"
        ),
        "sort" => name == "Reverse",
        _ => false,
    }
}

struct Deferred<'c, 'r, 'a, 'p, 's>(&'c mut Calls<'r, 'a, 'p, 's>);

impl<'e, 's: 'e> Visitor<'e, 's> for Deferred<'_, '_, '_, '_, 's> {
    fn expr(&mut self, expr: &'e Expr<'s>) -> bool {
        if let Expr::Call(call) = expr
            && self.0.names.callee(call) == Some(("time", "Since"))
        {
            let message = "call to time.Since is not deferred";
            self.0.report.add("defers", expr.pos(), message);
        }
        !matches!(expr, Expr::FuncLit(_))
    }
}

struct Calls<'r, 'a, 'p, 's> {
    names: &'r Names<'a, 'p, 's>,
    report: &'r mut Report<'a, 's>,
}

impl<'s> Calls<'_, '_, '_, 's> {
    fn atomic_assignment(&mut self, target: &Expr<'s>, call: &CallExpr<'s>) {
        let [address, _] = &*call.args else {
            return;
        };
        let is_atomic_add = self
            .names
            .callee(call)
            .is_some_and(|(package, name)| package == "sync/atomic" && ATOMIC_ADDS.contains(&name));
        if !is_atomic_add {
            return;
        }
        let is_same = match (address, target) {
            (Expr::Unary(unary), _) if unary.op == Token::And => {
                self.report.print(target) == self.report.print(&unary.x)
            }
            (_, Expr::Star(star)) => self.report.print(&star.x) == self.report.print(address),
            _ => false,
        };
        if is_same {
            let message = "direct assignment to atomic value";
            self.report.add("atomic", target.pos(), message);
        }
    }
}

impl<'e, 's: 'e> Visitor<'e, 's> for Calls<'_, '_, '_, 's> {
    fn expr(&mut self, expr: &'e Expr<'s>) -> bool {
        if let Expr::Call(call) = expr
            && call.args.len() == 1
            && let Expr::Ident(fun) = call.fun.unparen()
            && fun.name == "append"
            && self.names.is_predeclared(fun)
        {
            self.report
                .add("appends", expr.pos(), "append with no values");
        }
        true
    }

    fn stmt(&mut self, stmt: &'e Stmt<'s>) -> bool {
        match stmt {
            Stmt::Expr(expr) => {
                if let Expr::Call(call) = expr.unparen()
                    && let Some((package, name)) = self.names.callee(call)
                    && must_use_result(package, name)
                {
                    let message = format!("result of {package}.{name} call not used");
                    self.report.add("unusedresult", call.fun.pos(), message);
                }
            }
            Stmt::Defer(defer) => walk_expr(&mut Deferred(self), &defer.call),
            Stmt::Assign(assign)
                if assign.lhs.len() == assign.rhs.len()
                    && !(assign.lhs.len() == 1 && assign.tok == Token::Define) =>
            {
                for (target, value) in assign.lhs.iter().zip(assign.rhs.iter()) {
                    if let Expr::Call(call) = value {
                        self.atomic_assignment(target, call);
                    }
                }
            }
            _ => {}
        }
        true
    }
}

pub(super) fn check<'a, 's>(names: &Names<'a, '_, 's>, report: &mut Report<'a, 's>) {
    let source = report.source;
    walk_file(&mut Calls { names, report }, &source.file);
}
