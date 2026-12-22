use bumpalo::Bump;

use crate::ast::{Comments, Decl, File};
use crate::check::{Fingerprint, Shape, comment_letters};
use crate::imports;
use crate::parser::{ParseFailure, Parser};
use crate::printer::{Mode, Printed, Printer};
use crate::simplify;
use crate::source::{Lines, Pos};
use crate::token::Token;

const FIRST_CHUNK: usize = 1 << 14;

#[derive(Clone, Copy)]
pub(crate) struct Request {
    pub(crate) simplify: bool,
    pub(crate) limit: usize,
}

pub(crate) struct Rewritten {
    pub(crate) text: String,
    pub(crate) fingerprint: Option<Fingerprint>,
    pub(crate) body: Pos,
}

struct Pass {
    printer: Option<Printer<'static, 'static>>,
    shape: Option<Shape>,
}

impl Pass {
    fn header<'s>(&mut self, file: &File<'s>, comments: &Comments<'s>, lines: &Lines) {
        if let Some(shape) = &mut self.shape {
            shape.header(file);
            file.decls.iter().for_each(|decl| shape.decl(decl));
        }
        self.print(comments, lines, |printer| {
            printer.package_clause(file);
            file.decls.iter().for_each(|decl| printer.decl(decl));
        });
    }

    fn decl<'s>(&mut self, decl: &Decl<'s>, comments: &Comments<'s>, lines: &Lines) {
        if let Some(shape) = &mut self.shape {
            shape.decl(decl);
        }
        self.print(comments, lines, |printer| printer.decl(decl));
    }

    fn print<'a, 's>(
        &mut self,
        comments: &'a Comments<'s>,
        lines: &'a Lines,
        print: impl FnOnce(&mut Printer<'a, 's>),
    ) {
        if let Some(printer) = self.printer.take() {
            let mut printer = printer.attached(comments, lines);
            print(&mut printer);
            self.printer = Some(printer.detached());
        }
    }
}

fn prepare_header<'t>(
    parser: &mut Parser<'t, 't>,
    texts: &'t Bump,
    simplify: bool,
) -> Result<(File<'t>, Pos), ParseFailure> {
    let mut file = parser.header()?;
    let (next, start) = parser.next_token();
    if parser.is_on_line_of(file.decls.last().map_or(Pos::NONE, Decl::end)) {
        while let Some(decl) = parser.next_decl()? {
            file.decls.push(decl);
        }
    }
    let start = if next == Token::Eof { Pos::LAST } else { start };
    parser.merge_lines(|comments, lines| {
        imports::sort_imports(texts, &mut file.decls, comments, lines);
    });
    if simplify {
        simplify::drop_empty_groups(&mut file.decls, &parser.comments().groups);
        file.decls.iter_mut().for_each(simplify::simplify);
    }
    Ok((file, start))
}

fn run(source: &str, request: Request, pass: &mut Pass) -> Result<Outline, ParseFailure> {
    let texts = Bump::new();
    let idle = Bump::new();
    let mut arena = Bump::with_capacity(FIRST_CHUNK);
    let mut parser = Parser::new(&texts, &texts, source, request.limit)?;
    let (file, body) = prepare_header(&mut parser, &texts, request.simplify)?;
    pass.header(&file, parser.comments(), parser.lines());
    let mut parser = parser.in_arena(&idle);
    loop {
        let known = parser.comments().groups.len();
        let mut inner = parser.in_arena(&arena);
        let Some(mut decl) = inner.next_decl()? else {
            pass.print(inner.comments(), inner.lines(), Printer::end_file);
            return Ok(Outline {
                body,
                comments: comment_letters(&inner.comments().groups),
            });
        };
        let mut is_kept = true;
        if request.simplify {
            is_kept = !simplify::is_empty_group(&decl, &inner.comments().groups[known..]);
            simplify::simplify(&mut decl);
        }
        if is_kept {
            pass.decl(&decl, inner.comments(), inner.lines());
        }
        parser = inner.in_arena(&idle);
        arena.reset();
    }
}

struct Outline {
    body: Pos,
    comments: u64,
}

pub(crate) fn fingerprint(source: &str, request: Request) -> Result<Fingerprint, ParseFailure> {
    let mut pass = Pass {
        printer: None,
        shape: Some(Shape::default()),
    };
    let outline = run(source, request, &mut pass)?;
    Ok(pass.shape.unwrap_or_default().finish(outline.comments))
}

pub(crate) fn rewrite(
    source: &str,
    request: Request,
    mode: Mode,
    is_checked: bool,
) -> Result<Rewritten, ParseFailure> {
    let mut pass = Pass {
        printer: Some(Printer::for_file(mode, source.len())),
        shape: is_checked.then(Shape::default),
    };
    let outline = run(source, request, &mut pass)?;
    let fingerprint = pass.shape.map(|shape| shape.finish(outline.comments));
    let text = match pass.printer.map(Printer::output) {
        Some(Printed::Text(text)) => text,
        _ => rewrite(source, request, Mode::Marked, false)?.text,
    };
    Ok(Rewritten {
        text,
        fingerprint,
        body: outline.body,
    })
}
