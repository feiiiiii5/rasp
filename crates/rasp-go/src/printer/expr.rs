use std::borrow::Cow;

use crate::ast::{
    BasicLit, BinaryExpr, CallExpr, ChanDir, ChanType, CompositeLit, Expr, Field, FieldList,
    FuncLit, FuncType, IndexListExpr, KeyValueExpr, SelectorExpr, SliceExpr, TypeAssertExpr,
};
use crate::source::Pos;
use crate::token::{HIGHEST_PRECEDENCE, LOWEST_PRECEDENCE, Token, UNARY_PRECEDENCE};

use super::{NO_EXTRA_BLANK, NO_EXTRA_LINEBREAK, Printer, Space};

const LONGEST_LINE: i32 = 1_000_000;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ParamMode {
    Func,
    FuncType,
    TypeDecl,
}

#[derive(Clone, Copy)]
pub(super) struct ListLayout {
    pub(super) before: Pos,
    pub(super) after: Pos,
    pub(super) depth: i32,
    pub(super) trailing_comma: bool,
    pub(super) indent: bool,
}

impl ListLayout {
    pub(super) const fn plain(before: Pos, after: Pos, depth: i32) -> Self {
        Self {
            before,
            after,
            depth,
            trailing_comma: false,
            indent: true,
        }
    }

    const fn with_comma(before: Pos, after: Pos, depth: i32) -> Self {
        Self {
            before,
            after,
            depth,
            trailing_comma: true,
            indent: true,
        }
    }
}

struct SizeRun {
    log_sum: f64,
    count: u32,
}

impl SizeRun {
    fn breaks_alignment(&self, previous: i32, size: i32) -> bool {
        const SMALL: i32 = 40;
        const RATIO: f64 = 2.5;
        if previous <= 0 || size <= 0 {
            return true;
        }
        if self.count == 0 || previous <= SMALL && size <= SMALL {
            return false;
        }
        let mean = rough_exp2(self.log_sum / f64::from(self.count));
        let ratio = f64::from(size) / mean;
        RATIO * ratio <= 1.0 || RATIO <= ratio
    }

    fn add(&mut self, size: i32) {
        if size > 0 {
            self.log_sum += rough_log2(f64::from(size));
            self.count += 1;
        }
    }

    const fn reset(&mut self) {
        self.log_sum = 0.0;
        self.count = 0;
    }
}

fn rough_log2(x: f64) -> f64 {
    let bits = x.to_bits();
    let exponent = ((bits >> 52) & 0x7FF) as i32 - 1022;
    let fraction = f64::from_bits(bits & 0x000F_FFFF_FFFF_FFFF | 0x3FE0_0000_0000_0000);
    2.0f64.mul_add(fraction - 1.0, f64::from(exponent))
}

fn rough_exp2(x: f64) -> f64 {
    let whole = x.floor();
    (1.0 + (x - whole)) * 2.0f64.powi(whole as i32)
}

const fn reduce_depth(depth: i32) -> i32 {
    if depth > 2 { depth - 1 } else { 1 }
}

fn depth_increase(expr: &Expr<'_>, precedence: u8) -> i32 {
    match expr {
        Expr::Binary(binary) if binary.op.precedence() == precedence => 0,
        _ => 1,
    }
}

fn cutoff(expr: &BinaryExpr<'_>, depth: i32) -> u8 {
    let operators = expr.operators;
    if operators.max_problem > 0 {
        return operators.max_problem + 1;
    }
    match (operators.has4 && operators.has5, depth == 1) {
        (true, true) => 5,
        (false, true) => 6,
        (_, false) => 4,
    }
}

fn combines_with_name(expr: &Expr<'_>) -> bool {
    match expr {
        Expr::Star(x) => !x.x.is_type_element(),
        Expr::Binary(x) => combines_with_name(&x.x) && !x.y.is_type_element(),
        Expr::Paren(x) => !x.x.is_type_element(),
        _ => false,
    }
}

fn normalize_number<'v>(lit: &'v BasicLit<'_>) -> Cow<'v, str> {
    let value = lit.value;
    if !matches!(lit.kind, Token::Int | Token::Float | Token::Imag) || value.len() < 2 {
        return Cow::Borrowed(value);
    }
    let lower_last = |text: &str, from: char, to: &str| {
        text.rfind(from)
            .map(|index| format!("{}{to}{}", &text[..index], &text[index + 1..]))
    };
    let (prefix, rest) = value.split_at(2);
    match prefix {
        "0X" => {
            let value = format!("0x{rest}");
            Cow::Owned(lower_last(&value, 'P', "p").unwrap_or(value))
        }
        "0x" => lower_last(value, 'P', "p").map_or(Cow::Borrowed(value), Cow::Owned),
        "0O" => Cow::Owned(format!("0o{rest}")),
        "0B" => Cow::Owned(format!("0b{rest}")),
        "0o" | "0b" => Cow::Borrowed(value),
        _ => {
            if let Some(value) = lower_last(value, 'E', "e") {
                return Cow::Owned(value);
            }
            if value.ends_with('i') && !value.contains(['.', 'e']) {
                let trimmed = value.trim_start_matches(['0', '_']);
                return Cow::Borrowed(if trimmed == "i" { "0i" } else { trimmed });
            }
            Cow::Borrowed(value)
        }
    }
}

impl<'a, 's> Printer<'a, 's> {
    pub(super) fn ident_list(&mut self, list: &'a [Expr<'s>], indent: bool) {
        let mut layout = ListLayout::plain(Pos::NONE, Pos::NONE, 1);
        layout.indent = indent;
        self.expr_list(list, layout);
    }

    pub(super) fn expr_list(&mut self, list: &'a [Expr<'s>], layout: ListLayout) {
        let ([first, ..], [.., last]) = (list, list) else {
            return;
        };
        let before = self.line_for(layout.before);
        let after = self.line_for(layout.after);
        if list.len() == 1 && before == 0 && after == 0 {
            self.expr0(first, layout.depth);
            return;
        }
        if before > 0
            && (before == after
                || before == self.line_for(first.pos()) && before == self.line_for(last.end()))
        {
            for (index, x) in list.iter().enumerate() {
                if index > 0 {
                    self.set_pos(x.pos());
                    self.token_blank(Token::Comma);
                }
                self.expr0(x, layout.depth);
            }
            return;
        }
        self.broken_expr_list(list, layout, (before, after));
    }

    fn broken_expr_list(
        &mut self,
        list: &'a [Expr<'s>],
        layout: ListLayout,
        (before, after): (i32, i32),
    ) {
        let mut line = self.line_for(list[0].pos());
        let mut space = if layout.indent {
            Space::Indent
        } else {
            Space::Ignore
        };
        let mut previous_break = None;
        if before > 0 && before < line && self.linebreak(line, 0, space, true) > 0 {
            space = Space::Ignore;
            previous_break = Some(0);
        }
        let mut size = 0;
        let mut run = SizeRun {
            log_sum: 0.0,
            count: 0,
        };
        let mut previous_line = before;
        for (index, x) in list.iter().enumerate() {
            if self.abandoned() {
                return;
            }
            line = self.line_for(x.pos());
            let previous_size = size;
            size = self.element_size(x, before > 0 && after > 0);
            if self.abandoned() {
                return;
            }
            let new_section = run.breaks_alignment(previous_size, size);
            let needs_linebreak = 0 < previous_line && previous_line < line;
            if index > 0 {
                if !needs_linebreak {
                    self.set_pos(x.pos());
                }
                self.token(Token::Comma);
                let mut needs_blank = true;
                if needs_linebreak {
                    let gap = previous_break.map_or(0, |at| at + 1) < index;
                    let breaks = self.linebreak(line, 0, space, new_section || gap);
                    if breaks > 0 {
                        space = Space::Ignore;
                        previous_break = Some(index);
                        needs_blank = false;
                    }
                    if breaks > 1 {
                        run.reset();
                    }
                }
                if needs_blank {
                    self.blank();
                }
            }
            match x {
                Expr::KeyValue(pair) if list.len() > 1 && size > 0 && needs_linebreak => {
                    self.expr(&pair.key);
                    self.token_at(pair.colon, Token::Colon);
                    self.space(Space::Vtab);
                    self.expr(&pair.value);
                }
                _ => self.expr0(x, layout.depth),
            }
            run.add(size);
            previous_line = line;
        }
        let outdent = space == Space::Ignore && layout.indent;
        if layout.trailing_comma && after > 0 && self.pos.line < after {
            self.token(Token::Comma);
            if outdent {
                self.space(Space::Unindent);
            }
            self.space(Space::Formfeed);
        } else if outdent {
            self.space(Space::Unindent);
        }
    }

    fn element_size(&mut self, x: &'a Expr<'s>, has_layout: bool) -> i32 {
        if !has_layout {
            return 0;
        }
        let size = self.expr_size(x, LONGEST_LINE);
        if size > LONGEST_LINE {
            self.broke_line = true;
            return 0;
        }
        match x {
            Expr::KeyValue(pair) => self.expr_size(&pair.key, LONGEST_LINE),
            _ => size,
        }
    }

    pub(super) fn parameters(&mut self, fields: &'a FieldList<'s>, mode: ParamMode) {
        let (open, close) = if mode == ParamMode::Func {
            (Token::LParen, Token::RParen)
        } else {
            (Token::LBrack, Token::RBrack)
        };
        self.token_at(fields.opening, open);
        if !fields.list.is_empty() {
            let mut previous_line = self.line_for(fields.opening);
            let mut space = Space::Indent;
            for (index, param) in fields.list.iter().enumerate() {
                let line = self.line_for(param.pos());
                let end_line = self.line_for(param.end());
                let needs_linebreak = 0 < previous_line && previous_line < line;
                if index > 0 {
                    if !needs_linebreak {
                        self.set_pos(param.pos());
                    }
                    self.token(Token::Comma);
                }
                if needs_linebreak && self.linebreak(line, 0, space, true) > 0 {
                    space = Space::Ignore;
                } else if index > 0 {
                    self.blank();
                }
                if !param.names.is_empty() {
                    self.ident_list(param.names, space == Space::Indent);
                    self.blank();
                }
                self.expr(param.typ.unparen());
                previous_line = end_line;
            }
            let closing = self.line_for(fields.closing);
            if 0 < previous_line && previous_line < closing {
                self.token(Token::Comma);
                let _ = self.linebreak(closing, 0, Space::Ignore, true);
            } else if mode == ParamMode::TypeDecl
                && fields.count() == 1
                && combines_with_name(fields.list[0].typ.unparen())
            {
                self.token(Token::Comma);
            }
            if space == Space::Ignore {
                self.space(Space::Unindent);
            }
        }
        self.token_at(fields.closing, close);
    }

    pub(super) fn signature(&mut self, sig: &'a FuncType<'s>) {
        if let Some(params) = &sig.type_params {
            self.parameters(params, ParamMode::FuncType);
        }
        self.parameters(&sig.params, ParamMode::Func);
        let Some(results) = sig.results.as_ref().filter(|r| !r.list.is_empty()) else {
            return;
        };
        self.blank();
        match &*results.list {
            [single] if single.names.is_empty() => self.expr(single.typ.unparen()),
            _ => self.parameters(results, ParamMode::Func),
        }
    }

    fn fits_one_line(&mut self, field: &'a Field<'s>) -> bool {
        const MAX_SIZE: i32 = 30;
        if field.tag.is_some() || field.comment.is_some() {
            return false;
        }
        let names = i32::from(!field.names.is_empty());
        names + self.expr_size(&field.typ, MAX_SIZE) <= MAX_SIZE
    }

    fn method(&mut self, name: &'a Expr<'s>, typ: &'a Expr<'s>) {
        self.expr(name);
        match typ {
            Expr::Func(sig) => self.signature(sig),
            _ => self.expr(typ),
        }
    }

    fn one_line_fields(
        &mut self,
        fields: &'a FieldList<'s>,
        field: &'a Field<'s>,
        is_struct: bool,
    ) {
        self.set_pos(fields.opening);
        self.token_blank(Token::LBrace);
        match field.names.first() {
            None => self.expr(&field.typ),
            Some(name) if !is_struct => self.method(name, &field.typ),
            Some(_) => {
                for (index, name) in field.names.iter().enumerate() {
                    if index > 0 {
                        self.token_blank(Token::Comma);
                    }
                    self.expr(name);
                }
                self.blank();
                self.expr(&field.typ);
            }
        }
        self.blank();
        self.token_at(fields.closing, Token::RBrace);
    }

    fn field_list(&mut self, fields: &'a FieldList<'s>, is_struct: bool) {
        let has_comments = self.comment_before(self.position_for(fields.closing));
        let one_line = self.line_for(fields.opening) == self.line_for(fields.closing);
        if !has_comments && one_line {
            match &*fields.list {
                [] => {
                    self.token_at(fields.opening, Token::LBrace);
                    self.token_at(fields.closing, Token::RBrace);
                    return;
                }
                [field] if self.fits_one_line(field) => {
                    self.one_line_fields(fields, field, is_struct);
                    return;
                }
                _ => {}
            }
        }
        self.blank();
        self.token_at(fields.opening, Token::LBrace);
        self.space(Space::Indent);
        if has_comments || !fields.list.is_empty() {
            self.space(Space::Formfeed);
        }
        let separator = if fields.list.len() == 1 {
            Space::Blank
        } else {
            Space::Vtab
        };
        let slot = self.open_slot();
        for (index, field) in fields.list.iter().enumerate() {
            if self.abandoned() {
                return;
            }
            if index > 0 {
                let line = self.line_for(field.pos());
                let new_section = self.grew_since(slot);
                let _ = self.linebreak(line, 1, Space::Ignore, new_section);
            }
            self.set_comment(field.doc.as_ref());
            self.record_line(slot);
            if is_struct {
                self.struct_field(field, separator);
            } else {
                match field.names.first() {
                    Some(name) => self.method(name, &field.typ),
                    None => self.expr(&field.typ),
                }
                self.set_comment(field.comment.as_ref());
            }
        }
        self.close_slot(slot);
        self.space(Space::Unindent);
        self.space(Space::Formfeed);
        self.token_at(fields.closing, Token::RBrace);
    }

    fn struct_field(&mut self, field: &'a Field<'s>, separator: Space) {
        let mut extra_tabs = 2;
        if !field.names.is_empty() {
            self.ident_list(field.names, false);
            self.space(separator);
            extra_tabs = 1;
        }
        self.expr(&field.typ);
        if let Some(tag) = &field.tag {
            if !field.names.is_empty() && separator == Space::Vtab {
                self.space(separator);
            }
            self.space(separator);
            self.basic_lit(tag);
            extra_tabs = 0;
        }
        if field.comment.is_some() {
            for _ in 0..extra_tabs {
                self.space(separator);
            }
            self.set_comment(field.comment.as_ref());
        }
    }

    fn binary_expr(&mut self, x: &'a BinaryExpr<'s>, lowest: u8, depth: i32) {
        let precedence = x.op.precedence();
        if precedence < lowest {
            self.set_pos(x.start);
            self.token(Token::LParen);
            let depth = reduce_depth(depth);
            self.binary_expr(x, LOWEST_PRECEDENCE, depth);
            self.token(Token::RParen);
            return;
        }
        let mut print_blank = precedence < cutoff(x, depth);
        self.expr1(&x.x, precedence, depth + depth_increase(&x.x, precedence));
        if print_blank {
            self.blank();
        }
        let line = self.pos.line;
        let right_line = self.line_for(x.y.pos());
        self.token_at(x.op_pos, x.op);
        let mut indented = false;
        if line != right_line
            && line > 0
            && right_line > 0
            && self.linebreak(right_line, 1, Space::Indent, true) > 0
        {
            indented = true;
            print_blank = false;
        }
        if print_blank {
            self.blank();
        }
        self.expr1(&x.y, precedence + 1, depth + 1);
        if indented {
            self.space(Space::Unindent);
        }
    }

    pub(super) fn basic_lit(&mut self, lit: &'a BasicLit<'s>) {
        self.set_pos(lit.pos);
        if self.measuring {
            self.literal(lit.kind, lit.value);
        } else {
            self.literal(lit.kind, &normalize_number(lit));
        }
    }

    fn func_lit(&mut self, x: &'a FuncLit<'s>) {
        self.token_at(x.typ.pos(), Token::Func);
        let start = self.out.column - "func".len() as i32;
        self.signature(&x.typ);
        let header = self.distance_from(x.typ.pos(), start);
        self.func_body(header, Space::Blank, &x.body);
    }

    fn type_assert(&mut self, x: &'a TypeAssertExpr<'s>, depth: i32) {
        self.expr1(&x.x, HIGHEST_PRECEDENCE, depth);
        self.token(Token::Period);
        self.token_at(x.lparen, Token::LParen);
        match &x.typ {
            Some(typ) => self.expr(typ),
            None => self.token(Token::Type),
        }
        self.token_at(x.rparen, Token::RParen);
    }

    fn index_list(&mut self, x: &'a IndexListExpr<'s>, depth: i32) {
        self.expr1(&x.x, HIGHEST_PRECEDENCE, 1);
        self.token_at(x.lbrack, Token::LBrack);
        self.expr_list(
            x.indices,
            ListLayout::with_comma(x.lbrack, x.rbrack, depth + 1),
        );
        self.token_at(x.rbrack, Token::RBrack);
    }

    fn slice_expr(&mut self, x: &'a SliceExpr<'s>, depth: i32) {
        self.expr1(&x.x, HIGHEST_PRECEDENCE, 1);
        self.token_at(x.lbrack, Token::LBrack);
        let indices = [x.low.as_ref(), x.high.as_ref(), x.max.as_ref()];
        let indices = &indices[..if x.max.is_some() { 3 } else { 2 }];
        let present = indices.iter().flatten();
        let needs_blanks = depth <= 1
            && present.clone().count() > 1
            && present.clone().any(|x| matches!(x, Expr::Binary(_)));
        for (index, x) in indices.iter().enumerate() {
            if index > 0 {
                if needs_blanks && indices[index - 1].is_some() {
                    self.blank();
                }
                self.token(Token::Colon);
                if needs_blanks && x.is_some() {
                    self.blank();
                }
            }
            if let Some(x) = x {
                self.expr0(x, depth + 1);
            }
        }
        self.token_at(x.rbrack, Token::RBrack);
    }

    fn call(&mut self, x: &'a CallExpr<'s>, depth: i32) {
        let depth = if x.args.len() > 1 { depth + 1 } else { depth };
        let paren = match &x.fun {
            Expr::Func(_) => true,
            Expr::Chan(chan) => chan.dir == ChanDir::Recv,
            _ => false,
        };
        if paren {
            self.set_pos(x.start);
            self.token(Token::LParen);
        }
        let indented = match &x.fun {
            Expr::Selector(selector) => self.selector(selector, depth, true),
            Expr::Ident(name) => {
                self.set_pos(name.pos);
                self.word(name);
                false
            }
            fun => {
                self.expr1(fun, HIGHEST_PRECEDENCE, depth);
                false
            }
        };
        if paren {
            self.token(Token::RParen);
        }
        self.token_at(x.lparen, Token::LParen);
        if x.ellipsis.is_valid() {
            self.expr_list(x.args, ListLayout::plain(x.lparen, x.ellipsis, depth));
            self.token_at(x.ellipsis, Token::Ellipsis);
            if self.line_for(x.ellipsis) < self.line_for(x.rparen) {
                self.token(Token::Comma);
                self.space(Space::Formfeed);
            }
        } else {
            self.expr_list(x.args, ListLayout::with_comma(x.lparen, x.rparen, depth));
        }
        self.token_at(x.rparen, Token::RParen);
        if indented {
            self.space(Space::Unindent);
        }
    }

    fn composite_lit(&mut self, x: &'a CompositeLit<'s>, depth: i32) {
        if let Some(typ) = &x.typ {
            self.expr1(typ, HIGHEST_PRECEDENCE, depth);
        }
        self.level += 1;
        self.token_at(x.lbrace, Token::LBrace);
        self.expr_list(x.elts, ListLayout::with_comma(x.lbrace, x.rbrace, 1));
        let mut mode = NO_EXTRA_LINEBREAK;
        if !x.elts.is_empty() {
            mode |= NO_EXTRA_BLANK;
        }
        self.space(Space::Indent);
        self.space(Space::Unindent);
        self.toggle(mode);
        self.token_at(x.rbrace, Token::RBrace);
        self.toggle(mode);
        self.level -= 1;
    }

    fn chan_type(&mut self, x: &'a ChanType<'s>) {
        match x.dir {
            ChanDir::Both => self.token(Token::Chan),
            ChanDir::Recv => {
                self.token(Token::Arrow);
                self.token(Token::Chan);
            }
            ChanDir::Send => {
                self.token(Token::Chan);
                self.token_at(x.arrow, Token::Arrow);
            }
        }
        self.blank();
        self.expr(&x.value);
    }

    fn key_value(&mut self, x: &'a KeyValueExpr<'s>) {
        self.expr(&x.key);
        self.token_at(x.colon, Token::Colon);
        self.blank();
        self.expr(&x.value);
    }

    fn selector(&mut self, x: &'a SelectorExpr<'s>, depth: i32, is_method: bool) -> bool {
        if let Expr::Ident(name) = &x.x {
            self.set_pos(name.pos);
            self.word(name);
        } else {
            self.expr1(&x.x, HIGHEST_PRECEDENCE, depth);
        }
        self.token(Token::Period);
        if self.pos.is_valid() && self.pos.line < self.line_for(x.sel.pos) {
            self.space(Space::Indent);
            self.space(Space::Newline);
            self.set_pos(x.sel.pos);
            self.word(&x.sel);
            if !is_method {
                self.space(Space::Unindent);
            }
            return true;
        }
        self.set_pos(x.sel.pos);
        self.word(&x.sel);
        false
    }

    pub(super) fn expr1(&mut self, expr: &'a Expr<'s>, lowest: u8, depth: i32) {
        if self.abandoned() {
            return;
        }
        match expr {
            Expr::Ident(x) => {
                self.set_pos(x.pos);
                self.word(x);
            }
            Expr::BasicLit(x) => self.basic_lit(x),
            Expr::Binary(x) => self.binary_expr(x, lowest, depth),
            Expr::KeyValue(x) => self.key_value(x),
            Expr::Star(x) => {
                self.set_pos(x.star);
                let paren = UNARY_PRECEDENCE < lowest;
                if paren {
                    self.token(Token::LParen);
                }
                self.token(Token::Mul);
                self.expr(&x.x);
                if paren {
                    self.token(Token::RParen);
                }
            }
            Expr::Unary(x) => {
                self.set_pos(x.op_pos);
                if UNARY_PRECEDENCE < lowest {
                    self.token(Token::LParen);
                    self.expr(expr);
                    self.token(Token::RParen);
                } else {
                    self.token(x.op);
                    self.expr1(&x.x, UNARY_PRECEDENCE, depth);
                }
            }
            Expr::FuncLit(x) => self.func_lit(x),
            Expr::Paren(x) => {
                if matches!(x.x, Expr::Paren(_)) {
                    self.expr0(&x.x, depth);
                } else {
                    self.set_pos(x.lparen);
                    self.token(Token::LParen);
                    self.expr0(&x.x, reduce_depth(depth));
                    self.token_at(x.rparen, Token::RParen);
                }
            }
            Expr::Selector(x) => {
                let _ = self.selector(x, depth, false);
            }
            Expr::TypeAssert(x) => self.type_assert(x, depth),
            Expr::Index(x) => {
                self.expr1(&x.x, HIGHEST_PRECEDENCE, 1);
                self.token_at(x.lbrack, Token::LBrack);
                self.expr0(&x.index, depth + 1);
                self.token_at(x.rbrack, Token::RBrack);
            }
            Expr::IndexList(x) => self.index_list(x, depth),
            Expr::Slice(x) => self.slice_expr(x, depth),
            Expr::Call(x) => self.call(x, depth),
            Expr::CompositeLit(x) => self.composite_lit(x, depth),
            Expr::Ellipsis(x) => {
                self.set_pos(x.pos);
                self.token(Token::Ellipsis);
                if let Some(elt) = &x.elt {
                    self.expr(elt);
                }
            }
            Expr::Array(x) => {
                self.set_pos(x.lbrack);
                self.token(Token::LBrack);
                if let Some(len) = &x.len {
                    self.expr(len);
                }
                self.token(Token::RBrack);
                self.expr(&x.elt);
            }
            Expr::Struct(x) => {
                self.set_pos(x.pos);
                self.token(Token::Struct);
                self.field_list(&x.fields, true);
            }
            Expr::Func(x) => {
                self.set_pos(x.pos());
                self.token(Token::Func);
                self.signature(x);
            }
            Expr::Interface(x) => {
                self.set_pos(x.pos);
                self.token(Token::Interface);
                self.field_list(&x.methods, false);
            }
            Expr::Map(x) => {
                self.set_pos(x.pos);
                self.token(Token::Map);
                self.token(Token::LBrack);
                self.expr(&x.key);
                self.token(Token::RBrack);
                self.expr(&x.value);
            }
            Expr::Chan(x) => {
                self.set_pos(x.begin);
                self.chan_type(x);
            }
        }
    }

    pub(super) fn expr0(&mut self, expr: &'a Expr<'s>, depth: i32) {
        self.expr1(expr, LOWEST_PRECEDENCE, depth);
    }

    pub(super) fn expr(&mut self, expr: &'a Expr<'s>) {
        self.expr1(expr, LOWEST_PRECEDENCE, 1);
    }
}
