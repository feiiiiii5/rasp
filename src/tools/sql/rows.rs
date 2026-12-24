use std::ops::Range;

use anyhow::Result;
use rayon::prelude::*;

use super::lexer::{Kind, Lexer, Syntax};
use super::rules::SeenCases;
use super::shapes::{Formatted, starts_an_insert};

const SMALLEST: usize = 2048;
const AT_ONCE: usize = 256;
const LONGEST_LEAD: usize = 16 * 1024;

struct Row {
    place: Range<usize>,
    has_words: bool,
}

struct Rows<'a> {
    text: &'a str,
    rows: Vec<Row>,
}

impl<'a> Rows<'a> {
    fn of(text: &'a str, syntax: Syntax) -> Option<Self> {
        let mut depth = 0_usize;
        let (mut first, mut after_values, mut ended, mut closed) = (true, false, false, false);
        let mut start = None;
        let (mut has_words, mut has_end) = (false, false);
        let mut rows = Vec::new();
        for token in Lexer::new(text, syntax) {
            if token.kind == Kind::Comment {
                if !(first || closed) {
                    return None;
                }
                has_end |= closed;
                continue;
            }
            if (first && !starts_an_insert(&token)) || closed {
                return None;
            }
            first = false;
            let symbol = if token.kind == Kind::Symbol {
                token.text
            } else {
                ""
            };
            match symbol {
                "(" => {
                    if depth == 0 && after_values && !ended {
                        start = Some(token.start);
                        has_words = false;
                    }
                    depth += 1;
                }
                ")" => {
                    depth = depth.checked_sub(1)?;
                    if depth == 0
                        && let Some(start) = start.take()
                    {
                        rows.push(Row {
                            place: start..token.start + 1,
                            has_words,
                        });
                    }
                }
                ";" if depth == 0 => closed = true,
                _ => {
                    let is_word = token.kind == Kind::Word;
                    has_words |= is_word && !token.text.starts_with(|c: char| c.is_ascii_digit());
                    if depth == 0 && after_values && symbol != "," {
                        ended = true;
                    } else if depth == 0 && is_word && token.text.eq_ignore_ascii_case("values") {
                        after_values = true;
                    }
                }
            }
        }
        let rows = Self { text, rows };
        (rows.rows.len() > 2 && !(has_end && rows.are_on_one_line())).then_some(rows)
    }

    fn are_on_one_line(&self) -> bool {
        (1..self.rows.len()).all(|row| !self.between(row).contains('\n'))
    }

    fn end(&self, row: usize) -> usize {
        self.rows.get(row).map_or(0, |row| row.place.end)
    }

    fn first_start(&self) -> usize {
        self.rows.first().map_or(0, |row| row.place.start)
    }

    fn between(&self, row: usize) -> &'a str {
        let start = self.rows.get(row).map_or(0, |row| row.place.start);
        self.text.get(self.end(row - 1)..start).unwrap_or("")
    }

    fn simplest(&self) -> Option<&'a str> {
        self.rows
            .iter()
            .filter(|row| !row.has_words)
            .min_by_key(|row| row.place.len())
            .and_then(|row| self.text.get(row.place.clone()))
    }

    fn sample(&self, limit: usize) -> Option<usize> {
        let mut separators = (1..self.rows.len()).map(|row| {
            let (before, after) = self.between(row).split_once(',').unwrap_or_default();
            (before.contains('\n'), after.contains('\n'))
        });
        let first = separators.next()?;
        if separators.any(|other| other != first) {
            return None;
        }
        if first != (false, false) {
            return Some(0);
        }
        self.rows
            .iter()
            .position(|row| row.place.end - self.first_start() > beyond(limit))
            .filter(|last| last + 2 < self.rows.len())
    }

    fn lead(&self, sample: usize, limit: usize) -> Option<String> {
        let real = self.text.get(..self.end(sample))?;
        let lead = match self.simplest() {
            None => real.to_owned(),
            Some(row) => {
                let mut lead = [self.text.get(..self.first_start())?, row].concat();
                let separator = self.between(1);
                while !separator.contains('\n') && lead.len() - self.first_start() <= beyond(limit)
                {
                    lead.push_str(separator);
                    lead.push_str(row);
                }
                lead
            }
        };
        let is_short = lead.len() <= LONGEST_LEAD
            || lead.len().saturating_mul(self.rows.len()) <= self.text.len().saturating_mul(4);
        is_short.then_some(lead)
    }

    fn after(&self) -> String {
        let ending = if self.text.contains('\r') {
            ";\r\n"
        } else {
            ";\n"
        };
        let separator = self.between(1);
        let row = self
            .rows
            .first()
            .and_then(|row| self.text.get(row.place.clone()));
        if separator
            .trim_start_matches([' ', '\t'])
            .starts_with(['\r', '\n'])
        {
            let row = self.simplest().or(row);
            [separator, row.unwrap_or(""), ending].concat()
        } else {
            ending.to_owned()
        }
    }
}

const fn beyond(limit: usize) -> usize {
    limit * 4 + 8
}

fn last_tokens(text: &str, count: usize, syntax: Syntax) -> Option<usize> {
    let starts: Vec<_> = Lexer::new(text, syntax)
        .map(|token| token.start + token.text.len())
        .collect();
    starts
        .len()
        .checked_sub(count + 1)
        .and_then(|place| starts.get(place))
        .copied()
}

pub(super) fn format(
    text: &str,
    syntax: Syntax,
    limit: usize,
    run: impl Fn(&str) -> Result<Formatted> + Sync,
) -> Result<Formatted> {
    if text.len() < SMALLEST {
        return Ok(None);
    }
    let Some(rows) = Rows::of(text, syntax) else {
        return Ok(None);
    };
    let Some(sample) = rows.sample(limit) else {
        return Ok(None);
    };
    let (Some(real), Some(lead)) = (text.get(..rows.end(sample)), rows.lead(sample, limit)) else {
        return Ok(None);
    };
    let after = rows.after();
    let after_count = Lexer::new(&after, syntax).count();
    let Some((start, mut seen)) = run(&[real, &after].concat())? else {
        return Ok(None);
    };
    let Some(start) = last_tokens(&start, after_count, syntax).and_then(|end| start.get(..end))
    else {
        return Ok(None);
    };
    let last = rows.rows.len() - 1;
    let places: Vec<_> = (sample + 1..rows.rows.len()).collect();
    let parts = places
        .par_chunks(AT_ONCE)
        .map(|places| {
            let mut made = String::new();
            let mut all = SeenCases::default();
            let mut piece = lead.clone();
            for place in places {
                piece.truncate(lead.len());
                let ends = *place == last;
                let to = if ends { text.len() } else { rows.end(*place) };
                let own = text.get(rows.end(place - 1)..to).unwrap_or("");
                piece.push_str(own);
                if !ends {
                    piece.push_str(&after);
                }
                let Some((output, seen)) = run(&piece)? else {
                    return Ok(None);
                };
                let after = if ends { 0 } else { after_count };
                let count = Lexer::new(own, syntax).count();
                let Some(start) = last_tokens(&output, count + after, syntax) else {
                    return Ok(None);
                };
                let end = if ends {
                    Some(output.len())
                } else {
                    last_tokens(&output, after, syntax)
                };
                let Some(part) = end.and_then(|end| output.get(start..end)) else {
                    return Ok(None);
                };
                made.push_str(part);
                all.add(&seen);
            }
            Ok(Some((made, all)))
        })
        .collect::<Result<Option<Vec<_>>>>()?;
    let Some(parts) = parts else {
        return Ok(None);
    };
    let mut made = String::with_capacity(text.len());
    made.push_str(start);
    for (part, more) in parts {
        made.push_str(&part);
        seen.add(&more);
    }
    Ok(Some((made, seen)))
}
