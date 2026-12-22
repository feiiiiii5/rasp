use std::borrow::Cow;

use crate::ast::{Comment, CommentGroup};
use crate::comment_text::is_directive;
use crate::constraint;
use crate::doc;
use crate::source::{Pos, Position};
use crate::token::Token;

use super::{INFINITY, NO_EXTRA_BLANK, NO_EXTRA_LINEBREAK, Printer, Space, at_most_two};

#[derive(Clone, Copy)]
pub(super) struct CommentState<'a, 's> {
    pub(super) index: usize,
    group: Option<&'a CommentGroup<'s>>,
    pub(super) offset: i32,
    has_newline: bool,
}

impl CommentState<'_, '_> {
    pub(super) const fn exhausted() -> Self {
        Self {
            index: 0,
            group: None,
            offset: INFINITY,
            has_newline: false,
        }
    }
}

#[derive(Clone, Copy)]
struct Written {
    slash: Pos,
    is_line: bool,
}

impl Written {
    fn of(comment: &Comment<'_>) -> Self {
        Self {
            slash: comment.slash,
            is_line: comment.is_line(),
        }
    }
}

fn is_blank(text: &str) -> bool {
    text.bytes().all(|byte| byte <= b' ')
}

fn common_prefix<'t>(a: &'t str, b: &str) -> &'t str {
    let length = a
        .bytes()
        .zip(b.bytes())
        .take_while(|(x, y)| x == y && (*x <= b' ' || *x == b'*'))
        .count();
    &a[..length]
}

fn without_blanks(prefix: &str, first: &str) -> String {
    if is_blank(&first[2..]) {
        let mut end = prefix.len();
        let bytes = prefix.as_bytes();
        for _ in 0..3 {
            if end > 0 && bytes[end - 1] == b' ' {
                end -= 1;
            }
        }
        if end == prefix.len() && end > 0 && bytes[end - 1] == b'\t' {
            end -= 1;
        }
        return prefix[..end].to_owned();
    }
    let text = &first[2..];
    let blanks = text.bytes().take_while(|byte| *byte <= b' ').count();
    let suffix = if text.starts_with('\t') {
        text[..blanks].to_owned()
    } else {
        format!("  {}", &text[..blanks])
    };
    prefix
        .strip_suffix(suffix.as_str())
        .unwrap_or(prefix)
        .to_owned()
}

fn strip_common_prefix(lines: &mut [Cow<'_, str>]) {
    let count = lines.len();
    if count <= 1 {
        return;
    }
    let mut prefix: Option<String> = None;
    for line in &mut lines[1..count - 1] {
        if is_blank(line) {
            *line = Cow::Borrowed("");
        } else {
            let common = match &prefix {
                None => common_prefix(line, line),
                Some(prefix) => common_prefix(prefix, line),
            };
            prefix = Some(common.to_owned());
        }
    }
    let last = &lines[count - 1];
    let prefix = prefix.unwrap_or_else(|| common_prefix(last, last).to_owned());
    let (mut prefix, closing) = match prefix.split_once('*') {
        Some((before, _)) => (before.strip_suffix(' ').unwrap_or(before).to_owned(), " */"),
        None => (without_blanks(&prefix, &lines[0]), "*/"),
    };
    let before = last.split_once("*/").map_or(&**last, |(before, _)| before);
    if is_blank(before) {
        lines[count - 1] = Cow::Owned(format!("{prefix}{closing}"));
    } else {
        prefix = common_prefix(&prefix, last).to_owned();
    }
    for line in &mut lines[1..] {
        if !line.is_empty() {
            *line = Cow::Owned(line[prefix.len()..].to_owned());
        }
    }
}

fn all_stars(text: &str) -> bool {
    text.split('\n')
        .skip(1)
        .all(|line| line.trim_start_matches([' ', '\t']).starts_with('*'))
}

fn format_doc_comment<'s>(list: &[Comment<'s>]) -> Option<Vec<Comment<'s>>> {
    let first = list.first()?;
    let slash = first.slash;
    if list.len() == 1 && first.text.starts_with("/*") {
        let text = &first.text;
        if !text.contains('\n') || all_stars(text) {
            return None;
        }
        let body = &text[2..text.len() - 2];
        let text = format!("/*\n{}*/", doc::reformat(body));
        return Some(vec![Comment {
            slash,
            text: Cow::Owned(text),
        }]);
    }
    let mut text = String::new();
    let mut directives = Vec::new();
    for comment in list {
        let after = comment.text.strip_prefix("//")?;
        if is_directive(after) {
            directives.push(comment);
            continue;
        }
        text.push_str(after.strip_prefix(' ').unwrap_or(after));
        text.push('\n');
    }
    if text.is_empty() {
        return None;
    }
    let formatted = doc::reformat(&text);
    let comment = |text| Comment { slash, text };
    let mut out: Vec<Comment<'s>> = formatted
        .split_terminator('\n')
        .map(|line| {
            comment(match line {
                "" => Cow::Borrowed("//"),
                _ if line.starts_with('\t') => Cow::Owned(format!("//{line}")),
                _ => Cow::Owned(format!("// {line}")),
            })
        })
        .collect();
    if !directives.is_empty() {
        out.push(comment(Cow::Borrowed("//")));
        out.extend(
            directives
                .into_iter()
                .map(|directive| comment(directive.text.clone())),
        );
    }
    Some(out)
}

impl<'a, 's> Printer<'a, 's> {
    fn has_newline(&self, list: &[Comment<'s>]) -> bool {
        let line = list.first().map_or(0, |first| self.line_for(first.slash));
        list.iter().any(|comment| {
            comment.is_line()
                || memchr::memchr(b'\n', comment.text.as_bytes()).is_some()
                || self.line_for(comment.slash) != line
        })
    }

    pub(super) fn next_comment(&mut self) {
        if let Some(group) = self.group(self.upcoming.index) {
            self.upcoming = CommentState {
                index: self.upcoming.index + 1,
                group: Some(group),
                offset: self.position_for(group.pos()).offset,
                has_newline: self.has_newline(&group.list),
            };
            return;
        }
        self.upcoming.offset = INFINITY;
    }

    pub(super) const fn comment_before(&self, next: Position) -> bool {
        self.upcoming.offset < next.offset && (!self.implied_semi || !self.upcoming.has_newline)
    }

    pub(super) fn comment_size_before(&mut self, next: Position) -> i32 {
        let saved = self.upcoming;
        let mut size = 0;
        while self.comment_before(next) {
            let list = self.upcoming.group.map_or(&[][..], |group| &group.list);
            size += list
                .iter()
                .map(|comment| comment.text.len() as i32)
                .sum::<i32>();
            self.next_comment();
        }
        self.upcoming = saved;
        size
    }

    fn write_comment_prefix(
        &mut self,
        pos: Position,
        next: Position,
        previous: Option<Written>,
        token: Token,
    ) {
        if self.output.is_empty() {
            return;
        }
        if pos.line == self.last.line && previous.is_none_or(|previous| !previous.is_line) {
            let mut has_separator = false;
            if previous.is_none() {
                let mut end = 0;
                for (index, space) in self.pending.iter_mut().enumerate() {
                    match space {
                        Space::Blank => {
                            *space = Space::Ignore;
                            continue;
                        }
                        Space::Vtab => {
                            has_separator = true;
                            continue;
                        }
                        Space::Indent => continue,
                        _ => {}
                    }
                    end = index;
                    break;
                }
                self.write_whitespace(end);
            }
            if !has_separator {
                let separator = if pos.line == next.line { b' ' } else { b'\t' };
                self.write_byte(separator, 1);
            }
            return;
        }
        self.write_broken_comment_prefix(pos, next, previous, token);
    }

    fn write_broken_comment_prefix(
        &mut self,
        pos: Position,
        next: Position,
        previous: Option<Written>,
        token: Token,
    ) {
        let mut dropped_linebreak = false;
        let mut end = 0;
        for index in 0..self.pending.len() {
            match self.pending[index] {
                Space::Blank | Space::Vtab => {
                    self.pending[index] = Space::Ignore;
                    continue;
                }
                Space::Indent => continue,
                Space::Unindent => {
                    if self.pending.get(index + 1) == Some(&Space::Unindent)
                        || token != Token::RBrace && pos.column == next.column
                    {
                        continue;
                    }
                }
                Space::Newline | Space::Formfeed => {
                    self.pending[index] = Space::Ignore;
                    dropped_linebreak = previous.is_none();
                }
                Space::Ignore => {}
            }
            end = index;
            break;
        }
        self.write_whitespace(end);
        let mut count = 0;
        if pos.is_valid() && self.last.is_valid() {
            count = (pos.line - self.last.line).max(0);
        }
        if self.indent == 0 && dropped_linebreak {
            count += 1;
        }
        if count == 0 && previous.is_some_and(|previous| previous.is_line) {
            count = 1;
        }
        if count > 0 {
            self.write_byte(b'\x0C', at_most_two(count));
        }
    }

    fn write_comment(&mut self, comment: &Comment<'s>) {
        let text = &*comment.text;
        let mut pos = self.position_for(comment.slash);
        let indent = self.indent;
        if text.starts_with("//line ") && (!pos.is_valid() || pos.column == 1) {
            self.indent = 0;
        }
        if comment.is_line() {
            if constraint::is_go_build(text) {
                self.go_build.push(self.output.len());
            } else if constraint::is_plus_build(text) {
                self.plus_build.push(self.output.len());
            }
            self.write_string(pos, text.trim_end(), true);
            self.indent = indent;
            return;
        }
        let mut lines: Vec<Cow<'_, str>> = text.split('\n').map(Cow::Borrowed).collect();
        if pos.is_valid() && pos.column == 1 && self.indent > 0 {
            for line in &mut lines[1..] {
                *line = Cow::Owned(format!("   {line}"));
            }
        }
        strip_common_prefix(&mut lines);
        for (index, line) in lines.iter().enumerate() {
            if index > 0 {
                self.write_byte(b'\x0C', 1);
                pos = self.pos;
            }
            if !line.is_empty() {
                self.write_string(pos, line.trim_end(), true);
            }
        }
        self.indent = indent;
    }

    fn write_comment_suffix(&mut self, needs_linebreak: bool) -> (bool, bool) {
        let mut needs_linebreak = needs_linebreak;
        let mut wrote_newline = false;
        let mut dropped_formfeed = false;
        for space in &mut self.pending {
            match space {
                Space::Blank | Space::Vtab => *space = Space::Ignore,
                Space::Newline | Space::Formfeed => {
                    if needs_linebreak {
                        needs_linebreak = false;
                        wrote_newline = true;
                    } else {
                        dropped_formfeed |= *space == Space::Formfeed;
                        *space = Space::Ignore;
                    }
                }
                _ => {}
            }
        }
        self.write_whitespace(self.pending.len());
        if needs_linebreak {
            self.write_byte(b'\n', 1);
            wrote_newline = true;
        }
        (wrote_newline, dropped_formfeed)
    }

    fn is_doc_comment(&self, group: &CommentGroup<'s>, next: Position, token: Token) -> bool {
        token != Token::Ident
            && self.last_tok != Token::Import
            && self.position_for(group.pos()).column == 1
            && self.position_for(group.end().plus(1)) == next
    }

    pub(super) fn intersperse_comments(&mut self, next: Position, token: Token) -> (bool, bool) {
        let mut last = None;
        while self.comment_before(next) {
            let Some(group) = self.upcoming.group else {
                break;
            };
            let is_doc = self.is_doc_comment(group, next, token);
            let formatted = if is_doc {
                format_doc_comment(&group.list)
            } else {
                None
            };
            let list = formatted.as_deref().unwrap_or(&group.list);
            if list.is_empty() {
                self.write_comment_prefix(self.position_for(group.pos()), next, last, token);
                self.pos = next;
                self.last = next;
                self.next_comment();
                return self.write_comment_suffix(false);
            }
            for comment in list {
                self.write_comment_prefix(self.position_for(comment.slash), next, last, token);
                self.write_comment(comment);
                last = Some(Written::of(comment));
            }
            if is_doc && let Some(original) = group.list.last() {
                last = Some(Written::of(original));
                self.pos = self.position_for(original.end());
                self.last = self.pos;
            }
            self.next_comment();
        }
        let Some(last) = last else {
            return (false, false);
        };
        let mut needs_linebreak = false;
        if self.mode & NO_EXTRA_BLANK == 0
            && !last.is_line
            && self.line_for(last.slash) == next.line
            && token != Token::Comma
            && (token != Token::RParen || self.prev_open == Token::LParen)
            && (token != Token::RBrack || self.prev_open == Token::LBrack)
        {
            if self.pending.iter().any(|space| space.is_break())
                && self.mode & NO_EXTRA_LINEBREAK == 0
                && self.level == 0
            {
                needs_linebreak = true;
            } else {
                self.write_byte(b' ', 1);
            }
        }
        if last.is_line
            || token == Token::Eof
            || token == Token::RBrace && self.mode & NO_EXTRA_LINEBREAK == 0
        {
            needs_linebreak = true;
        }
        self.write_comment_suffix(needs_linebreak)
    }
}
