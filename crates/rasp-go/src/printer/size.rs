use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};
use std::mem;

use crate::ast::{Block, Expr, Stmt};
use crate::source::Pos;
use crate::token::Token;

use super::{ESCAPE, INFINITY, Printer};

#[derive(Default)]
pub(super) struct AddressHasher(u64);

impl Hasher for AddressHasher {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.0 = (self.0 ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01B3);
        }
    }

    fn write_usize(&mut self, address: usize) {
        self.0 = (address as u64)
            .wrapping_mul(0x9E37_79B9_7F4A_7C15)
            .rotate_left(26);
    }
}

type AddressMap = HashMap<usize, i32, BuildHasherDefault<AddressHasher>>;

#[derive(Default)]
pub(super) struct Sizes {
    exprs: AddressMap,
    stmts: AddressMap,
    buffers: Vec<Vec<u8>>,
}

fn trimmed_size(output: &[u8]) -> usize {
    let mut size = 0;
    let mut spaces = 0;
    let mut escaped = false;
    for byte in output {
        match byte {
            &ESCAPE => {
                if !escaped {
                    size += mem::take(&mut spaces);
                }
                escaped = !escaped;
            }
            b' ' | b'\t' | b'\x0B' if !escaped => spaces += 1,
            _ => {
                size += mem::take(&mut spaces) + 1;
            }
        }
    }
    size
}

const fn at_most(size: usize, max: i32) -> i32 {
    if size > max as usize {
        max + 1
    } else {
        size as i32
    }
}

impl<'a, 's> Printer<'a, 's> {
    fn measure(&mut self, max: i32, print: impl FnOnce(&mut Self)) -> i32 {
        let mut sizes = mem::take(&mut self.sizes);
        let mut output = sizes.buffers.pop().unwrap_or_default();
        output.clear();
        let mut printer = Self::new(self.file, self.lines, output, sizes);
        printer.measuring = true;
        printer.line_hint.set(self.line_hint.get());
        print(&mut printer);
        let mut size = max + 1;
        if !printer.broke_line {
            printer.finish();
            if !printer.broke_line {
                size = at_most(trimmed_size(&printer.output), max);
            }
        }
        self.sizes = printer.sizes;
        self.sizes.buffers.push(printer.output);
        size
    }

    pub(super) const fn abandoned(&self) -> bool {
        self.measuring && self.broke_line
    }

    pub(super) fn expr_size(&mut self, expr: &'a Expr<'s>, max: i32) -> i32 {
        match expr {
            Expr::Ident(ident) => return at_most(ident.name.len(), max),
            Expr::BasicLit(lit) => {
                if lit.kind == Token::String
                    && memchr::memchr2(b'\n', b'\x0C', lit.value.as_bytes()).is_some()
                {
                    return max + 1;
                }
                return at_most(lit.value.len(), max);
            }
            _ => {}
        }
        let address = std::ptr::from_ref(expr).addr();
        if let Some(size) = self.sizes.exprs.get(&address) {
            return *size;
        }
        let size = self.measure(max, |printer| printer.expr(expr));
        let _ = self.sizes.exprs.insert(address, size);
        size
    }

    fn stmt_size(&mut self, stmt: &'a Stmt<'s>, max: i32) -> i32 {
        let address = std::ptr::from_ref(stmt).addr();
        if let Some(size) = self.sizes.stmts.get(&address) {
            return *size;
        }
        let size = self.measure(max, |printer| {
            if matches!(stmt, Stmt::Labeled(_)) {
                printer.indent = 1;
            }
            printer.stmt(stmt, false);
        });
        let _ = self.sizes.stmts.insert(address, size);
        size
    }

    fn body_size(&mut self, body: &'a Block<'s>, max: i32) -> i32 {
        if self.line_for(body.lbrace) != self.line_for(body.rbrace) || body.list.len() > 5 {
            return max + 1;
        }
        let mut size = self.comment_size_before(self.position_for(body.rbrace));
        for (index, stmt) in body.list.iter().enumerate() {
            if size > max {
                break;
            }
            if index > 0 {
                size += 2;
            }
            size += self.stmt_size(stmt, max);
        }
        size
    }

    pub(super) fn fits_on_header_line(
        &mut self,
        header: i32,
        body: &'a Block<'s>,
        max: i32,
    ) -> bool {
        header != INFINITY && header + self.body_size(body, max) <= max
    }

    pub(super) fn distance_from(&self, start: Pos, column: i32) -> i32 {
        if start.is_valid() && self.pos.is_valid() && self.line_for(start) == self.pos.line {
            self.out.column - column
        } else {
            INFINITY
        }
    }
}
