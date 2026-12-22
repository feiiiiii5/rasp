use std::cmp::Ordering;
use std::mem;

use crate::ast::{CommentGroup, CommentId, Decl, Expr, File, GenDecl, ImportSpec, Spec};
use crate::comment_text::comment_text;
use crate::literal::unquote;
use crate::pdqsort;
use crate::source::{Lines, Pos};
use crate::token::Token;

struct Attached {
    left: bool,
    id: CommentId,
}

struct Entry<'s> {
    spec: Box<ImportSpec<'s>>,
    path: Vec<u8>,
    comment: String,
    attached: Vec<Attached>,
}

impl<'s> Entry<'s> {
    fn new(spec: Box<ImportSpec<'s>>, comments: &[CommentGroup<'s>]) -> Self {
        let comment = spec
            .comment
            .and_then(|id| comments.get(id.0 as usize))
            .map_or_else(String::new, comment_text);
        Self {
            path: unquote(&spec.path.value).unwrap_or_default(),
            comment,
            attached: Vec::new(),
            spec,
        }
    }

    fn compare(&self, other: &Self) -> Ordering {
        self.path
            .cmp(&other.path)
            .then_with(|| self.spec.local_name().cmp(other.spec.local_name()))
            .then_with(|| self.comment.cmp(&other.comment))
    }

    fn is_covered_by(&self, next: &Self) -> bool {
        self.path == next.path
            && self.spec.local_name() == next.spec.local_name()
            && self.spec.comment.is_none()
    }
}

pub(crate) fn sort_imports(file: &mut File<'_>, lines: &mut Lines) {
    let File {
        decls,
        comments,
        order,
        ..
    } = file;
    for decl in decls {
        let Decl::Gen(decl) = decl else {
            break;
        };
        if decl.tok != Token::Import {
            break;
        }
        if decl.lparen.is_valid() {
            sort_block(decl, comments, order, lines);
        }
    }
}

fn sort_block<'s>(
    decl: &mut GenDecl<'s>,
    comments: &mut [CommentGroup<'s>],
    order: &mut [CommentId],
    lines: &mut Lines,
) {
    let rparen = decl.rparen;
    let mut sorted = Vec::with_capacity(decl.specs.len());
    let mut run: Vec<Box<ImportSpec<'s>>> = Vec::new();
    for spec in mem::take(&mut decl.specs) {
        let Spec::Import(spec) = spec else {
            continue;
        };
        if let Some(last) = run.last()
            && lines.line(spec.pos()) > 1 + lines.line(last.end())
        {
            sorted.extend(sort_run(
                mem::take(&mut run),
                rparen,
                comments,
                order,
                lines,
            ));
        }
        run.push(spec);
    }
    sorted.extend(sort_run(run, rparen, comments, order, lines));
    if let Some(last) = sorted.last() {
        let last_line = lines.line(last.pos());
        let mut line = lines.line(rparen);
        while line > last_line + 1 {
            line -= 1;
            lines.merge(line);
        }
    }
    decl.specs = sorted.into_iter().map(Spec::Import).collect();
}

fn comments_within(
    comments: &[CommentGroup<'_>],
    order: &[CommentId],
    begin: Pos,
    end: Pos,
) -> std::ops::Range<usize> {
    let before = |id: &CommentId| comments[id.0 as usize].end() < end;
    let last = order.iter().take_while(|id| before(id)).count();
    let first = order[..last]
        .iter()
        .take_while(|id| comments[id.0 as usize].pos() < begin)
        .count();
    first..last
}

fn attach_comments(
    entries: &mut [Entry<'_>],
    spans: &[(Pos, Pos)],
    groups: impl Iterator<Item = (CommentId, Pos)>,
    lines: &Lines,
) {
    let mut index = 0;
    for (id, pos) in groups {
        while index + 1 < spans.len() && spans[index + 1].0 <= pos {
            index += 1;
        }
        let mut left = false;
        if index == 0 && spans[index].0 > pos {
            left = true;
        } else if index + 1 < spans.len() && lines.line(spans[index].0) + 1 == lines.line(pos) {
            index += 1;
            left = true;
        }
        entries[index].attached.push(Attached { left, id });
    }
}

fn sort_run<'s>(
    run: Vec<Box<ImportSpec<'s>>>,
    rparen: Pos,
    comments: &mut [CommentGroup<'s>],
    order: &mut [CommentId],
    lines: &mut Lines,
) -> Vec<Box<ImportSpec<'s>>> {
    let spans: Vec<(Pos, Pos)> = run.iter().map(|spec| (spec.pos(), spec.end())).collect();
    let ([(begin, _), _, ..], [.., (_, end)]) = (spans.as_slice(), spans.as_slice()) else {
        return run;
    };
    let end_line = lines.line(*end);
    let limit = if end_line as usize == lines.count() {
        *end
    } else {
        lines.start(end_line + 1)
    };
    let range = comments_within(comments, order, lines.start(lines.line(*begin)), limit);
    let mut entries: Vec<Entry<'s>> = run
        .into_iter()
        .map(|spec| Entry::new(spec, comments))
        .collect();
    let groups = order[range.clone()]
        .iter()
        .map(|id| (*id, comments[id.0 as usize].pos()));
    attach_comments(&mut entries, &spans, groups, lines);
    pdqsort::sort_by(&mut entries, Entry::compare);

    let mut deduped: Vec<Entry<'s>> = Vec::with_capacity(entries.len());
    let mut entries = entries.into_iter().peekable();
    while let Some(entry) = entries.next() {
        if entries.peek().is_some_and(|next| entry.is_covered_by(next)) {
            let line = lines.line(entry.spec.pos());
            if line != lines.line(rparen) {
                lines.merge(line);
            }
        } else {
            deduped.push(entry);
        }
    }

    for (entry, (start, end)) in deduped.iter_mut().zip(&spans) {
        if let Some(Expr::Ident(name)) = &mut entry.spec.name {
            name.pos = *start;
        }
        let path = &mut entry.spec.path;
        path.end = start.plus((path.end.0 - path.pos.0) as usize);
        path.pos = *start;
        entry.spec.end_pos = *end;
        for attached in &entry.attached {
            for comment in &mut comments[attached.id.0 as usize].list {
                comment.slash = if attached.left { start.minus(1) } else { *end };
            }
        }
    }
    pdqsort::sort_by(&mut order[range], |a, b| {
        comments[a.0 as usize]
            .pos()
            .cmp(&comments[b.0 as usize].pos())
    });
    deduped.into_iter().map(|entry| entry.spec).collect()
}
