use crate::ast::{Block, Expr, IfStmt, LabeledStmt, RangeStmt, ReturnStmt, Stmt, TypeSwitchStmt};
use crate::source::Pos;
use crate::token::Token;
use crate::walk::{Visitor, walk_expr};

use super::expr::ListLayout;
use super::{NO_EXTRA_LINEBREAK, Printer, Space};

struct BareLiterals {
    found: bool,
}

fn is_type_name(expr: &Expr<'_>) -> bool {
    match expr {
        Expr::Ident(_) => true,
        Expr::Selector(x) => is_type_name(&x.x),
        _ => false,
    }
}

impl<'a, 's> Visitor<'a, 's> for BareLiterals {
    fn expr(&mut self, expr: &'a Expr<'s>) -> bool {
        match expr {
            Expr::Paren(_) => false,
            Expr::CompositeLit(x) => {
                self.found |= x.typ.as_ref().is_some_and(is_type_name);
                false
            }
            _ => true,
        }
    }
}

fn strip_parens<'a, 's>(expr: &'a Expr<'s>) -> &'a Expr<'s> {
    let mut expr = expr;
    while let Expr::Paren(paren) = expr {
        let mut literals = BareLiterals { found: false };
        walk_expr(&mut literals, &paren.x);
        if literals.found {
            break;
        }
        expr = &paren.x;
    }
    expr
}

fn is_literal_like(expr: &Expr<'_>) -> bool {
    match expr.unparen() {
        Expr::CompositeLit(_) => true,
        Expr::Unary(x) => x.op == Token::And && matches!(x.x.unparen(), Expr::CompositeLit(_)),
        _ => false,
    }
}

impl<'a, 's> Printer<'a, 's> {
    fn stmt_list(&mut self, list: &'a [Stmt<'s>], indent: bool, next_is_brace: bool) {
        if indent {
            self.space(Space::Indent);
        }
        let slot = self.open_slot();
        let mut printed = 0;
        for stmt in list {
            if self.abandoned() {
                return;
            }
            if matches!(stmt, Stmt::Empty { .. }) {
                continue;
            }
            if !self.output.is_empty() {
                let new_section = printed == 0 || !indent || self.grew_since(slot);
                let _ = self.linebreak(self.line_for(stmt.pos()), 1, Space::Ignore, new_section);
            }
            self.record_line(slot);
            self.stmt(stmt, next_is_brace && printed + 1 == list.len());
            let mut inner = stmt;
            while let Stmt::Labeled(labeled) = inner {
                self.line_slots[slot] += 1;
                inner = &labeled.stmt;
            }
            printed += 1;
        }
        self.close_slot(slot);
        if indent {
            self.space(Space::Unindent);
        }
    }

    pub(super) fn block(&mut self, block: &'a Block<'s>, indent: bool) {
        self.token_at(block.lbrace, Token::LBrace);
        self.stmt_list(&block.list, indent, true);
        let _ = self.linebreak(self.line_for(block.rbrace), 1, Space::Ignore, true);
        self.token_at(block.rbrace, Token::RBrace);
    }

    pub(super) fn func_body(&mut self, header: i32, separator: Space, body: &'a Block<'s>) {
        const MAX_SIZE: i32 = 100;
        self.without_level(|printer| {
            if !printer.fits_on_header_line(header, body, MAX_SIZE) {
                printer.blank();
                printer.block(body, true);
                return;
            }
            printer.space(separator);
            printer.token_at(body.lbrace, Token::LBrace);
            if !body.list.is_empty() {
                printer.blank();
                for (index, stmt) in body.list.iter().enumerate() {
                    if index > 0 {
                        printer.token_blank(Token::Semicolon);
                    }
                    printer.stmt(stmt, index + 1 == body.list.len());
                }
                printer.blank();
            }
            printer.toggle(NO_EXTRA_LINEBREAK);
            printer.token_at(body.rbrace, Token::RBrace);
            printer.toggle(NO_EXTRA_LINEBREAK);
        });
    }

    fn control_clause(
        &mut self,
        is_for: bool,
        init: Option<&'a Stmt<'s>>,
        cond: Option<&'a Expr<'s>>,
        post: Option<&'a Stmt<'s>>,
    ) {
        self.blank();
        let mut needs_blank = cond.is_some();
        let semicolons = init.is_some() || post.is_some();
        if semicolons {
            if let Some(init) = init {
                self.stmt(init, false);
            }
            self.token_blank(Token::Semicolon);
        }
        if let Some(cond) = cond {
            self.expr(strip_parens(cond));
        }
        if semicolons && is_for {
            self.token_blank(Token::Semicolon);
            needs_blank = post.is_some();
            if let Some(post) = post {
                self.stmt(post, false);
            }
        }
        if needs_blank {
            self.blank();
        }
    }

    fn should_indent_results(&self, list: &[Expr<'s>]) -> bool {
        let ([first, ..], [.., last]) = (list, list) else {
            return false;
        };
        let start = self.line_for(first.pos());
        if list.len() < 2 || start >= self.line_for(last.end()) {
            return false;
        }
        let mut multi_line = 0;
        let mut line = start;
        for x in list {
            let begin = self.line_for(x.pos());
            let end = self.line_for(x.end());
            if line < begin {
                return true;
            }
            if begin < end && !is_literal_like(x) {
                multi_line += 1;
            }
            line = end;
        }
        multi_line > 1
    }

    fn labeled(&mut self, s: &'a LabeledStmt<'s>, next_is_brace: bool) {
        self.space(Space::Unindent);
        self.expr(&s.label);
        self.token_at(s.colon, Token::Colon);
        self.space(Space::Indent);
        if let Stmt::Empty { semicolon, .. } = &s.stmt {
            if !next_is_brace {
                self.space(Space::Newline);
                self.token_at(*semicolon, Token::Semicolon);
                return;
            }
        } else {
            let _ = self.linebreak(self.line_for(s.stmt.pos()), 1, Space::Ignore, true);
        }
        self.stmt(&s.stmt, next_is_brace);
    }

    fn return_stmt(&mut self, s: &'a ReturnStmt<'s>) {
        self.token(Token::Return);
        if s.results.is_empty() {
            return;
        }
        self.blank();
        let mut layout = ListLayout::plain(Pos::NONE, Pos::NONE, 1);
        if self.should_indent_results(&s.results) {
            layout.indent = false;
            self.space(Space::Indent);
            self.expr_list(&s.results, layout);
            self.space(Space::Unindent);
        } else {
            self.expr_list(&s.results, layout);
        }
    }

    fn if_stmt(&mut self, s: &'a IfStmt<'s>, next_is_brace: bool) {
        self.token(Token::If);
        self.control_clause(false, s.init.as_ref(), Some(&s.cond), None);
        self.block(&s.body, true);
        if let Some(otherwise) = &s.otherwise {
            self.blank();
            self.token_blank(Token::Else);
            self.stmt(otherwise, next_is_brace);
        }
    }

    fn type_switch(&mut self, s: &'a TypeSwitchStmt<'s>) {
        self.token(Token::Switch);
        if let Some(init) = &s.init {
            self.blank();
            self.stmt(init, false);
            self.token(Token::Semicolon);
        }
        self.blank();
        self.stmt(&s.assign, false);
        self.blank();
        self.block(&s.body, false);
    }

    fn range_stmt(&mut self, s: &'a RangeStmt<'s>) {
        self.token_blank(Token::For);
        if let Some(key) = &s.key {
            self.expr(key);
            if let Some(value) = &s.value {
                self.set_pos(value.pos());
                self.token_blank(Token::Comma);
                self.expr(value);
            }
            self.blank();
            self.set_pos(s.tok_pos);
            self.token_blank(s.tok);
        }
        self.token_blank(Token::Range);
        self.expr(strip_parens(&s.x));
        self.blank();
        self.block(&s.body, true);
    }

    fn select(&mut self, body: &'a Block<'s>) {
        self.token_blank(Token::Select);
        if body.list.is_empty() && !self.comment_before(self.position_for(body.rbrace)) {
            self.token_at(body.lbrace, Token::LBrace);
            self.token_at(body.rbrace, Token::RBrace);
        } else {
            self.block(body, false);
        }
    }

    fn clause_body(&mut self, colon: Pos, body: &'a [Stmt<'s>], next_is_brace: bool) {
        self.token_at(colon, Token::Colon);
        self.stmt_list(body, true, next_is_brace);
    }

    pub(super) fn stmt(&mut self, stmt: &'a Stmt<'s>, next_is_brace: bool) {
        if self.abandoned() {
            return;
        }
        self.set_pos(stmt.pos());
        match stmt {
            Stmt::Decl(s) => self.gen_decl(s),
            Stmt::Empty { .. } => {}
            Stmt::Labeled(s) => self.labeled(s, next_is_brace),
            Stmt::Expr(s) => self.expr0(s, 1),
            Stmt::Send(s) => {
                self.expr0(&s.chan, 1);
                self.blank();
                self.set_pos(s.arrow);
                self.token_blank(Token::Arrow);
                self.expr0(&s.value, 1);
            }
            Stmt::IncDec(s) => {
                self.expr0(&s.x, 2);
                self.token_at(s.tok_pos, s.tok);
            }
            Stmt::Assign(s) => {
                let depth = if s.lhs.len() > 1 && s.rhs.len() > 1 {
                    2
                } else {
                    1
                };
                self.expr_list(&s.lhs, ListLayout::plain(stmt.pos(), s.tok_pos, depth));
                self.blank();
                self.set_pos(s.tok_pos);
                self.token_blank(s.tok);
                self.expr_list(&s.rhs, ListLayout::plain(s.tok_pos, Pos::NONE, depth));
            }
            Stmt::Go(s) => {
                self.token_blank(Token::Go);
                self.expr(&s.call);
            }
            Stmt::Defer(s) => {
                self.token_blank(Token::Defer);
                self.expr(&s.call);
            }
            Stmt::Return(s) => self.return_stmt(s),
            Stmt::Branch(s) => {
                self.token(s.tok);
                if let Some(label) = &s.label {
                    self.blank();
                    self.expr(label);
                }
            }
            Stmt::Block(s) => self.block(s, true),
            Stmt::If(s) => self.if_stmt(s, next_is_brace),
            Stmt::Case(s) => {
                if s.list.is_empty() {
                    self.token(Token::Default);
                } else {
                    self.token_blank(Token::Case);
                    self.expr_list(&s.list, ListLayout::plain(s.pos, s.colon, 1));
                }
                self.clause_body(s.colon, &s.body, next_is_brace);
            }
            Stmt::Switch(s) => {
                self.token(Token::Switch);
                self.control_clause(false, s.init.as_ref(), s.tag.as_ref(), None);
                self.block(&s.body, false);
            }
            Stmt::TypeSwitch(s) => self.type_switch(s),
            Stmt::Comm(s) => {
                match &s.comm {
                    Some(comm) => {
                        self.token_blank(Token::Case);
                        self.stmt(comm, false);
                    }
                    None => self.token(Token::Default),
                }
                self.clause_body(s.colon, &s.body, next_is_brace);
            }
            Stmt::Select(s) => self.select(&s.body),
            Stmt::For(s) => {
                self.token(Token::For);
                self.control_clause(true, s.init.as_ref(), s.cond.as_ref(), s.post.as_ref());
                self.block(&s.body, true);
            }
            Stmt::Range(s) => self.range_stmt(s),
        }
    }
}
