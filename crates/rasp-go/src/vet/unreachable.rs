use std::collections::{HashMap, HashSet};

use crate::ast::{Block, CallExpr, Decl, Expr, File, Spec, Stmt};
use crate::token::Token;
use crate::walk::{Visitor, walk_file};

use super::Report;
use super::names::Names;

const PANIC: &str = "panic";

type Address = usize;

fn address(stmt: &Stmt<'_>) -> Address {
    std::ptr::from_ref(stmt).addr()
}

fn is_named(expr: &Expr<'_>, name: &str) -> bool {
    matches!(expr, Expr::Ident(ident) if ident.name == name)
}

fn declares_panic(file: &File<'_>) -> bool {
    file.decls.iter().any(|decl| match decl {
        Decl::Func(decl) => decl.recv.is_none() && is_named(&decl.name, PANIC),
        Decl::Gen(decl) => decl.specs.iter().any(|spec| match spec {
            Spec::Import(_) => false,
            Spec::Value(spec) => spec.names.iter().any(|name| is_named(name, PANIC)),
            Spec::Type(spec) => is_named(&spec.name, PANIC),
        }),
    })
}

struct Flow<'r, 'a, 'p, 's> {
    report: &'r mut Report<'a, 's>,
    names: &'r Names<'a, 'p, 's>,
    declares_panic: bool,
    has_break: HashSet<Address>,
    has_goto: HashSet<&'s str>,
    labels: HashMap<&'s str, Address>,
    break_target: Option<Address>,
    reachable: bool,
}

impl<'s> Flow<'_, '_, '_, 's> {
    fn is_panic(&self, call: &CallExpr<'s>) -> bool {
        !self.declares_panic
            && call
                .fun
                .as_ident()
                .is_some_and(|fun| fun.name == PANIC && !self.names.is_local(fun))
    }

    fn find_labels_in(&mut self, stmts: &[Stmt<'s>]) {
        for stmt in stmts {
            self.find_labels(stmt);
        }
    }

    fn find_labels_in_target(&mut self, target: &Stmt<'s>, body: &Block<'s>) {
        let outer = self.break_target.replace(address(target));
        self.find_labels_in(&body.list);
        self.break_target = outer;
    }

    fn find_labels(&mut self, stmt: &Stmt<'s>) {
        match stmt {
            Stmt::Block(x) => self.find_labels_in(&x.list),
            Stmt::Branch(x) => {
                let label = x.label.as_ref().and_then(Expr::as_ident);
                match (x.tok, label) {
                    (Token::Goto, Some(label)) => {
                        let _ = self.has_goto.insert(label.name);
                    }
                    (Token::Break, None) => self.has_break.extend(self.break_target),
                    (Token::Break, Some(label)) => {
                        self.has_break.extend(self.labels.get(label.name));
                    }
                    _ => {}
                }
            }
            Stmt::If(x) => {
                self.find_labels_in(&x.body.list);
                if let Some(otherwise) = &x.otherwise {
                    self.find_labels(otherwise);
                }
            }
            Stmt::Labeled(x) => {
                if let Some(label) = x.label.as_ident() {
                    let _ = self.labels.insert(label.name, address(&x.stmt));
                }
                self.find_labels(&x.stmt);
            }
            Stmt::For(x) => self.find_labels_in_target(stmt, &x.body),
            Stmt::Range(x) => self.find_labels_in_target(stmt, &x.body),
            Stmt::Select(x) => self.find_labels_in_target(stmt, &x.body),
            Stmt::Switch(x) => self.find_labels_in_target(stmt, &x.body),
            Stmt::TypeSwitch(x) => self.find_labels_in_target(stmt, &x.body),
            Stmt::Comm(x) => self.find_labels_in(&x.body),
            Stmt::Case(x) => self.find_labels_in(&x.body),
            _ => {}
        }
    }

    fn find_dead_in(&mut self, stmts: &[Stmt<'s>]) {
        for stmt in stmts {
            self.find_dead(stmt);
        }
    }

    fn any_clause_continues(&mut self, body: &Block<'s>) -> (bool, bool) {
        let mut any_reachable = false;
        let mut has_default = false;
        for clause in &body.list {
            let stmts = match clause {
                Stmt::Case(clause) => {
                    has_default |= clause.list.is_empty();
                    &clause.body
                }
                Stmt::Comm(clause) => &clause.body,
                _ => continue,
            };
            self.reachable = true;
            self.find_dead_in(stmts);
            any_reachable |= self.reachable;
        }
        (any_reachable, has_default)
    }

    fn switch(&mut self, stmt: &Stmt<'s>, body: &Block<'s>) {
        let (any_reachable, has_default) = self.any_clause_continues(body);
        self.reachable = any_reachable || self.has_break.contains(&address(stmt)) || !has_default;
    }

    fn find_dead(&mut self, stmt: &Stmt<'s>) {
        if let Stmt::Labeled(x) = stmt
            && x.label
                .as_ident()
                .is_some_and(|label| self.has_goto.contains(label.name))
        {
            self.reachable = true;
        }
        if !self.reachable && !matches!(stmt, Stmt::Empty { .. }) {
            self.report
                .add("unreachable", stmt.pos(), "unreachable code");
            self.reachable = true;
        }
        match stmt {
            Stmt::Block(x) => self.find_dead_in(&x.list),
            Stmt::Branch(_) | Stmt::Return(_) => self.reachable = false,
            Stmt::Expr(expr) => {
                if let Expr::Call(call) = &**expr
                    && self.is_panic(call)
                {
                    self.reachable = false;
                }
            }
            Stmt::For(x) => {
                self.find_dead_in(&x.body.list);
                self.reachable = x.cond.is_some() || self.has_break.contains(&address(stmt));
            }
            Stmt::If(x) => {
                self.find_dead_in(&x.body.list);
                let after_body = self.reachable;
                self.reachable = true;
                if let Some(otherwise) = &x.otherwise {
                    self.find_dead(otherwise);
                    self.reachable |= after_body;
                }
            }
            Stmt::Labeled(x) => self.find_dead(&x.stmt),
            Stmt::Range(x) => {
                self.find_dead_in(&x.body.list);
                self.reachable = true;
            }
            Stmt::Select(x) => {
                let (any_reachable, _) = self.any_clause_continues(&x.body);
                self.reachable = any_reachable || self.has_break.contains(&address(stmt));
            }
            Stmt::Switch(x) => self.switch(stmt, &x.body),
            Stmt::TypeSwitch(x) => self.switch(stmt, &x.body),
            _ => {}
        }
    }
}

struct Functions<'r, 'a, 'p, 's> {
    report: &'r mut Report<'a, 's>,
    names: &'r Names<'a, 'p, 's>,
    declares_panic: bool,
}

impl<'s> Functions<'_, '_, '_, 's> {
    fn body(&mut self, body: &Block<'s>) {
        let mut flow = Flow {
            report: self.report,
            names: self.names,
            declares_panic: self.declares_panic,
            has_break: HashSet::new(),
            has_goto: HashSet::new(),
            labels: HashMap::new(),
            break_target: None,
            reachable: true,
        };
        flow.find_labels_in(&body.list);
        flow.find_dead_in(&body.list);
    }
}

impl<'e, 's: 'e> Visitor<'e, 's> for Functions<'_, '_, '_, 's> {
    fn expr(&mut self, expr: &'e Expr<'s>) -> bool {
        if let Expr::FuncLit(literal) = expr {
            self.body(&literal.body);
        }
        true
    }
}

pub(super) fn check<'a, 's>(names: &Names<'a, '_, 's>, report: &mut Report<'a, 's>) {
    let file = &report.source.file;
    let mut functions = Functions {
        declares_panic: declares_panic(file),
        names,
        report,
    };
    for decl in &file.decls {
        if let Decl::Func(decl) = decl
            && let Some(body) = &decl.body
        {
            functions.body(body);
        }
    }
    walk_file(&mut functions, file);
}
