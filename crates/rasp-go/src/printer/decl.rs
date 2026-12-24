use crate::ast::{Decl, File, FuncDecl, GenDecl, ImportSpec, Spec, ValueSpec};
use crate::literal::unquote;
use crate::source::Pos;
use crate::token::Token;
use crate::unicode::is_visible;

use super::expr::{ListLayout, ParamMode};
use super::{Printer, Space};

fn keep_type_column(specs: &[Spec<'_>]) -> Vec<bool> {
    let mut keep = vec![false; specs.len()];
    let mut run = None;
    let mut keep_type = false;
    for (index, spec) in specs.iter().enumerate() {
        let Spec::Value(value) = spec else {
            continue;
        };
        if value.values.is_empty() {
            if let Some(start) = run.take() {
                keep[start..index].fill(keep_type);
            }
        } else if run.is_none() {
            run = Some(index);
            keep_type = false;
        }
        keep_type |= value.typ.is_some();
    }
    if let Some(start) = run {
        keep[start..].fill(keep_type);
    }
    keep
}

fn canonical_import_path(quoted: &str) -> Option<String> {
    const ILLEGAL: &str = "!\"#$%&'()*,:;<=>?[\\]^{|}`\u{FFFD}";
    let path = unquote(quoted)?.into_owned();
    let path = String::from_utf8(path).ok()?;
    let legal = |c| is_visible(c) && !ILLEGAL.contains(c);
    if path.is_empty() || !path.chars().all(legal) {
        return None;
    }
    Some(format!("\"{path}\""))
}

impl<'a, 's> Printer<'a, 's> {
    fn aligned_value_spec(&mut self, s: &'a ValueSpec<'s>, keep_type: bool) {
        self.set_comment(s.doc.as_ref());
        self.ident_list(s.names, false);
        let mut extra_tabs = 3;
        if s.typ.is_some() || keep_type {
            self.space(Space::Vtab);
            extra_tabs -= 1;
        }
        if let Some(typ) = &s.typ {
            self.expr(typ);
        }
        if !s.values.is_empty() {
            self.space(Space::Vtab);
            self.token_blank(Token::Assign);
            self.expr_list(s.values, ListLayout::plain(Pos::NONE, Pos::NONE, 1));
            extra_tabs -= 1;
        }
        if s.comment.is_some() {
            for _ in 0..extra_tabs {
                self.space(Space::Vtab);
            }
            self.set_comment(s.comment.as_ref());
        }
    }

    fn import_spec(&mut self, s: &'a ImportSpec<'s>) {
        self.set_comment(s.doc.as_ref());
        if let Some(name) = &s.name {
            self.expr(name);
            self.blank();
        }
        match canonical_import_path(s.path.value) {
            Some(path) => {
                self.set_pos(s.path.pos);
                self.literal(Token::String, &path);
            }
            None => self.basic_lit(&s.path),
        }
        self.set_comment(s.comment.as_ref());
        self.set_pos(s.end_pos);
    }

    fn spec(&mut self, spec: &'a Spec<'s>, count: usize, indent: bool) {
        match spec {
            Spec::Import(s) => self.import_spec(s),
            Spec::Value(s) => {
                self.set_comment(s.doc.as_ref());
                self.ident_list(s.names, indent);
                if let Some(typ) = &s.typ {
                    self.blank();
                    self.expr(typ);
                }
                if !s.values.is_empty() {
                    self.blank();
                    self.token_blank(Token::Assign);
                    self.expr_list(s.values, ListLayout::plain(Pos::NONE, Pos::NONE, 1));
                }
                self.set_comment(s.comment.as_ref());
            }
            Spec::Type(s) => {
                self.set_comment(s.doc.as_ref());
                self.expr(&s.name);
                if let Some(params) = &s.type_params {
                    self.parameters(params, ParamMode::TypeDecl);
                }
                self.space(if count == 1 {
                    Space::Blank
                } else {
                    Space::Vtab
                });
                if s.assign.is_valid() {
                    self.token_blank(Token::Assign);
                }
                self.expr(&s.typ);
                self.set_comment(s.comment.as_ref());
            }
        }
    }

    fn grouped_specs(&mut self, d: &'a GenDecl<'s>) {
        let count = d.specs.len();
        let keep = if count > 1 && matches!(d.tok, Token::Const | Token::Var) {
            Some(keep_type_column(d.specs))
        } else {
            None
        };
        self.space(Space::Indent);
        self.space(Space::Formfeed);
        let slot = self.open_slot();
        for (index, spec) in d.specs.iter().enumerate() {
            if self.abandoned() {
                return;
            }
            if index > 0 {
                let new_section = self.grew_since(slot);
                let _ = self.linebreak(self.line_for(spec.pos()), 1, Space::Ignore, new_section);
            }
            self.record_line(slot);
            match (spec, &keep) {
                (Spec::Value(value), Some(keep)) => self.aligned_value_spec(value, keep[index]),
                _ => self.spec(spec, count, false),
            }
        }
        self.close_slot(slot);
        self.space(Space::Unindent);
        self.space(Space::Formfeed);
    }

    pub(super) fn gen_decl(&mut self, d: &'a GenDecl<'s>) {
        self.set_comment(d.doc.as_ref());
        self.set_pos(d.pos);
        self.token_blank(d.tok);
        match &*d.specs {
            [spec] if !d.lparen.is_valid() => self.spec(spec, 1, true),
            specs => {
                self.token_at(d.lparen, Token::LParen);
                if !specs.is_empty() {
                    self.grouped_specs(d);
                }
                self.token_at(d.rparen, Token::RParen);
            }
        }
    }

    fn func_decl(&mut self, d: &'a FuncDecl<'s>) {
        self.set_comment(d.doc.as_ref());
        self.set_pos(d.typ.func);
        self.token_blank(Token::Func);
        let start = self.out.column - "func ".len() as i32;
        if let Some(recv) = &d.recv {
            self.parameters(recv, ParamMode::Func);
            self.blank();
        }
        self.expr(&d.name);
        self.signature(&d.typ);
        if let Some(body) = &d.body {
            let header = self.distance_from(d.typ.func, start);
            self.func_body(header, Space::Vtab, body);
        }
    }

    fn spans_lines(&self, decl: &Decl<'s>) -> bool {
        self.line_for(decl.end()) > self.line_for(decl.pos())
    }

    pub(crate) fn package_clause(&mut self, file: &'a File<'s>) {
        self.set_comment(file.doc.as_ref());
        self.set_pos(file.package);
        self.token_blank(Token::Package);
        self.expr(&file.name);
    }

    pub(crate) fn decl(&mut self, decl: &'a Decl<'s>) {
        let token = decl.token();
        let min = if self.previous_decl != token || decl.doc().is_some() {
            2
        } else {
            1
        };
        self.previous_decl = token;
        let new_section = token == Token::Func && self.spans_lines(decl);
        let _ = self.linebreak(self.line_for(decl.pos()), min, Space::Ignore, new_section);
        match decl {
            Decl::Gen(d) => self.gen_decl(d),
            Decl::Func(d) => self.func_decl(d),
        }
    }

    pub(crate) fn end_file(&mut self) {
        self.space(Space::Newline);
        self.finish();
    }
}
