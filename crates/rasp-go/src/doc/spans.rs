use super::chars::{is_digit, is_letter, is_upper};
use super::lines::{is_indented, is_list, leading_space};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Code,
    Heading,
    List,
    OldHeading,
    Paragraph,
}

#[derive(Clone, Copy)]
pub(super) struct Span {
    pub(super) start: usize,
    pub(super) end: usize,
    pub(super) kind: Kind,
}

pub(super) fn parse(lines: &[&str]) -> Vec<Span> {
    let mut spans = Vec::new();
    let mut next = 0;
    let mut forced_until = 0;
    while let Some(blank_count) = lines[next..].iter().position(|line| !line.is_empty()) {
        let start = next + blank_count;
        next = start;
        if start < forced_until || is_indented(lines[start]) {
            let kind = if is_list(lines[start]) {
                Kind::List
            } else {
                Kind::Code
            };
            next = indented_end(lines, start, forced_until);
            spans.push(Span {
                start,
                end: next,
                kind,
            });
            continue;
        }
        let limit = unindented_end(lines, start);
        let end = misindented_start(lines, start, limit).unwrap_or(limit);
        if end < limit {
            forced_until = limit;
        }
        if end > start {
            spans.push(Span {
                start,
                end,
                kind: unindented_kind(lines, start, end),
            });
            next = end;
        }
    }
    spans
}

fn indented_end(lines: &[&str], start: usize, forced_until: usize) -> usize {
    let mut unindented_items = start < forced_until && is_list(lines[start]);
    let mut end = start + 1;
    for (index, line) in lines.iter().enumerate().skip(start + 1) {
        if line.is_empty() {
            unindented_items = false;
        } else if index < forced_until || is_indented(line) || (unindented_items && is_list(line)) {
            end = index + 1;
        } else {
            break;
        }
    }
    if lines.get(end).is_some_and(|line| line.starts_with('}')) {
        end + 1
    } else {
        end
    }
}

fn unindented_end(lines: &[&str], start: usize) -> usize {
    lines[start + 1..]
        .iter()
        .position(|line| line.is_empty() || is_indented(line))
        .map_or(lines.len(), |length| start + 1 + length)
}

fn misindented_start(lines: &[&str], start: usize, limit: usize) -> Option<usize> {
    let follower = lines.get(limit)?;
    if follower.is_empty() || is_list(follower) {
        return None;
    }
    let last = lines[limit - 1];
    if is_list(last) {
        let items = lines[start..limit]
            .iter()
            .rev()
            .take_while(|line| is_list(line))
            .count();
        return Some(limit - items);
    }
    last.ends_with(['{', '\\']).then_some(limit - 1)
}

fn unindented_kind(lines: &[&str], start: usize, end: usize) -> Kind {
    if end - start != 1 {
        Kind::Paragraph
    } else if is_heading(lines[start]) {
        Kind::Heading
    } else if is_isolated(lines, start) && is_old_heading(lines[start].trim()) {
        Kind::OldHeading
    } else {
        Kind::Paragraph
    }
}

fn is_heading(line: &str) -> bool {
    line.strip_prefix('#')
        .is_some_and(|rest| is_indented(rest) && !rest.trim().is_empty())
}

fn is_isolated(lines: &[&str], index: usize) -> bool {
    index > 0
        && lines[index - 1].is_empty()
        && lines.get(index + 1).is_some_and(|line| line.is_empty())
        && lines
            .get(index + 2)
            .is_some_and(|line| leading_space(line).is_empty())
}

fn is_old_heading(line: &str) -> bool {
    line.starts_with(|c| is_letter(c) && is_upper(c))
        && line.ends_with(|c| is_letter(c) || is_digit(c))
        && !line.contains(|c| ";:!?+*/=[]{}_^\u{b0}&\u{a7}~%#@<\">\\".contains(c))
        && tails(line, '\'').all(|tail| tail == "s" || tail.starts_with("s "))
        && tails(line, '.').all(|tail| !tail.is_empty() && !tail.starts_with(' '))
}

fn tails(line: &str, mark: char) -> impl Iterator<Item = &str> {
    line.match_indices(mark)
        .map(|(index, found)| &line[index + found.len()..])
}
