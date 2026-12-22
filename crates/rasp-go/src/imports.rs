use std::borrow::Cow;
use std::cell::OnceCell;
use std::cmp::Ordering;
use std::mem;

use bumpalo::Bump;

use crate::ast::{CommentGroup, CommentId, Comments, Decl, Expr, GenDecl, Ident, ImportSpec, Spec};
use crate::comment_text::comment_text;
use crate::literal::unquote;
use crate::pdqsort;
use crate::source::{MergedLines, Pos};
use crate::token::Token;

struct Attached {
    left: bool,
    id: CommentId,
}

struct Entry<'s> {
    spec: &'s mut ImportSpec<'s>,
    path: Cow<'s, [u8]>,
    comment: OnceCell<String>,
    attached: Vec<Attached>,
}

impl<'s> Entry<'s> {
    fn new(spec: &'s mut ImportSpec<'s>) -> Self {
        Self {
            path: unquote(spec.path.value).unwrap_or_default(),
            comment: OnceCell::new(),
            attached: Vec::new(),
            spec,
        }
    }

    fn comment(&self, comments: &[CommentGroup<'s>]) -> &str {
        self.comment.get_or_init(|| {
            self.spec
                .comment
                .and_then(|id| comments.get(id.0 as usize))
                .map_or_else(String::new, comment_text)
        })
    }

    fn compare(&self, other: &Self, comments: &[CommentGroup<'s>]) -> Ordering {
        self.path
            .cmp(&other.path)
            .then_with(|| self.spec.local_name().cmp(other.spec.local_name()))
            .then_with(|| self.comment(comments).cmp(other.comment(comments)))
    }

    fn move_to(&mut self, arena: &'s Bump, start: Pos, end: Pos, comments: &[CommentGroup<'s>]) {
        if let Some(Expr::Ident(name)) = &mut self.spec.name {
            *name = arena.alloc(Ident {
                pos: start,
                name: name.name,
            });
        }
        let path = &mut self.spec.path;
        path.end = start.after(path.end.offset() - path.pos.offset());
        path.pos = start;
        self.spec.end_pos = end;
        for attached in &self.attached {
            let slash = if attached.left { start.before(1) } else { end };
            for comment in comments[attached.id.0 as usize].list {
                comment.slash.set(slash);
            }
        }
    }

    fn is_covered_by(&self, next: &Self) -> bool {
        self.path == next.path
            && self.spec.local_name() == next.spec.local_name()
            && self.spec.comment.is_none()
    }
}

struct Ordered<'c, 's> {
    groups: &'c mut [CommentGroup<'s>],
    order: &'c mut [CommentId],
    latest_starts: Vec<Pos>,
    latest_ends: Vec<Pos>,
}

impl<'s> Ordered<'_, 's> {
    fn group(&self, index: usize) -> &CommentGroup<'s> {
        &self.groups[self.order[index].0 as usize]
    }

    fn within(&self, begin: Pos, end: Pos) -> std::ops::Range<usize> {
        let mut last = self.latest_ends.partition_point(|latest| *latest < end);
        if last == self.latest_ends.len() {
            while last < self.order.len() && self.group(last).end() < end {
                last += 1;
            }
        }
        let mut first = self
            .latest_starts
            .partition_point(|latest| *latest < begin)
            .min(last);
        if first == self.latest_starts.len() {
            while first < last && self.group(first).pos() < begin {
                first += 1;
            }
        }
        first..last
    }

    fn settle(&mut self, range: std::ops::Range<usize>) {
        self.latest_starts.truncate(range.start);
        self.latest_ends.truncate(range.start);
        for index in self.latest_starts.len()..range.end {
            let (start, end) = (self.group(index).pos(), self.group(index).end());
            let latest =
                |latest: &[Pos], pos: Pos| latest.last().map_or(pos, |last| pos.max(*last));
            self.latest_starts.push(latest(&self.latest_starts, start));
            self.latest_ends.push(latest(&self.latest_ends, end));
        }
    }

    fn sort(&mut self, range: std::ops::Range<usize>) {
        let groups = &*self.groups;
        pdqsort::sort_by(&mut self.order[range], |a, b| {
            groups[a.0 as usize].pos().cmp(&groups[b.0 as usize].pos())
        });
    }
}

pub(crate) fn sort_imports<'s>(
    arena: &'s Bump,
    decls: &mut [Decl<'s>],
    comments: &mut Comments<'s>,
    lines: &mut MergedLines<'_>,
) {
    let mut comments = Ordered {
        groups: &mut comments.groups,
        order: &mut comments.order,
        latest_starts: Vec::new(),
        latest_ends: Vec::new(),
    };
    for decl in decls {
        let Decl::Gen(decl) = decl else {
            break;
        };
        if decl.tok != Token::Import {
            break;
        }
        if decl.lparen.is_valid() {
            sort_block(arena, decl, &mut comments, lines);
        }
    }
}

fn sort_block<'s>(
    arena: &'s Bump,
    decl: &mut GenDecl<'s>,
    comments: &mut Ordered<'_, 's>,
    lines: &mut MergedLines<'_>,
) {
    let rparen = decl.rparen;
    let mut sorted = Vec::with_capacity(decl.specs.len());
    let mut run: Vec<&'s mut ImportSpec<'s>> = Vec::with_capacity(decl.specs.len());
    for spec in mem::take(&mut decl.specs) {
        let Spec::Import(spec) = spec else {
            continue;
        };
        if let Some(last) = run.last() {
            let last_line = lines.line(last.end());
            if lines.line(spec.pos()) > lines.next(last_line) {
                sort_run(arena, &mut run, &mut sorted, rparen, comments, lines);
            }
        }
        run.push(spec);
    }
    sort_run(arena, &mut run, &mut sorted, rparen, comments, lines);
    if let Some(last) = sorted.last() {
        let last_line = lines.line(last.pos());
        let kept = lines.next(last_line);
        while kept < lines.line(rparen) {
            lines.merge_next(kept);
        }
    }
    decl.specs = arena.alloc_slice_fill_iter(sorted.into_iter().map(Spec::Import));
}

fn attach_comments(
    entries: &mut [Entry<'_>],
    spans: &[(Pos, Pos)],
    groups: impl Iterator<Item = (CommentId, Pos)>,
    lines: &mut MergedLines<'_>,
) {
    let mut index = 0;
    for (id, pos) in groups {
        while index + 1 < spans.len() && spans[index + 1].0 <= pos {
            index += 1;
        }
        let mut left = false;
        if index == 0 && spans[index].0 > pos {
            left = true;
        } else if index + 1 < spans.len() {
            let line = lines.line(spans[index].0);
            if lines.next(line) == lines.line(pos) {
                index += 1;
                left = true;
            }
        }
        entries[index].attached.push(Attached { left, id });
    }
}

fn sort_run<'s>(
    arena: &'s Bump,
    run: &mut Vec<&'s mut ImportSpec<'s>>,
    sorted: &mut Vec<&'s mut ImportSpec<'s>>,
    rparen: Pos,
    comments: &mut Ordered<'_, 's>,
    lines: &mut MergedLines<'_>,
) {
    let spans: Vec<(Pos, Pos)> = run.iter().map(|spec| (spec.pos(), spec.end())).collect();
    let ([(begin, _), _, ..], [.., (_, end)]) = (spans.as_slice(), spans.as_slice()) else {
        sorted.append(run);
        return;
    };
    let end_line = lines.line(*end);
    let after = lines.next(end_line);
    let limit = if after == lines.count() {
        *end
    } else {
        lines.start(after)
    };
    let begin_line = lines.line(*begin);
    let range = comments.within(lines.start(begin_line), limit);
    let mut entries: Vec<Entry<'s>> = run.drain(..).map(Entry::new).collect();
    let groups = comments.order[range.clone()]
        .iter()
        .map(|id| (*id, comments.groups[id.0 as usize].pos()));
    attach_comments(&mut entries, &spans, groups, lines);
    let groups = &*comments.groups;
    pdqsort::sort_by(&mut entries, |a, b| a.compare(b, groups));

    let mut spans = spans.into_iter();
    let mut entries = entries.into_iter().peekable();
    while let Some(mut entry) = entries.next() {
        if entries.peek().is_some_and(|next| entry.is_covered_by(next)) {
            let line = lines.line(entry.spec.pos());
            if line != lines.line(rparen) {
                lines.merge_next(line);
            }
        } else if let Some((start, end)) = spans.next() {
            entry.move_to(arena, start, end, comments.groups);
            sorted.push(entry.spec);
        }
    }
    comments.sort(range.clone());
    comments.settle(range);
}
