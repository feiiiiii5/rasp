use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

use anyhow::Result;
use hashbrown::HashMap;
use rayon::prelude::*;
use sqruff_lib::core::config::Value;

use super::config::Settings;
use super::fixed::{Piece, Rewritten, Setup, Unparsed, Use, line_ending};
use super::guard::Difference;
use super::lexer::{Kind, Lexer, Syntax};
use super::rules::Seen;

const LARGEST_WHOLE: usize = 1 << 20;

pub(super) fn format(path: &Path, settings: &Settings, text: &str) -> Result<Rewritten> {
    let setup = Setup::of(settings.clone(), text, Use::Format)?;
    if !setup.formats_by_piece(text) {
        return setup.fix(path, text);
    }
    let pieces = cut(text, setup.syntax());
    let last = pieces.len().saturating_sub(1);
    let ending = line_ending(text);
    let format = |setup: &Setup, index: usize| {
        let text = pieces.get(index).copied().unwrap_or("");
        let last = index == last;
        setup.fix_like_others(path, Piece { text, last, ending })
    };
    let stop = AtomicUsize::new(usize::MAX);
    let formatted = (0..pieces.len())
        .into_par_iter()
        .map(|index| {
            if index > stop.load(Ordering::Relaxed) {
                return Ok(None);
            }
            let found = format(&setup, index)?;
            if matches!(found.0, Rewritten::Unparsed(_)) {
                _ = stop.fetch_min(index, Ordering::Relaxed);
            }
            Ok(Some(found))
        })
        .collect::<Result<Vec<_>>>()?;
    let stop = stop.into_inner();
    let lines: usize = pieces.iter().take(stop).map(|piece| lines_of(piece)).sum();
    let mut results = Vec::with_capacity(formatted.len());
    for (index, found) in formatted.into_iter().enumerate() {
        match found {
            Some((Rewritten::Unparsed(unparsed), _)) if index == stop => {
                return not_parsed(&setup, path, text, unparsed.later(lines));
            }
            Some(found) => results.push(found),
            None => {}
        }
    }
    let mut keywords = Policy::of(settings, KEYWORDS);
    let mut literals = Policy::of(settings, LITERALS);
    let mut again = Vec::new();
    for (index, (_, seen)) in results.iter().enumerate() {
        let mut policies = Vec::new();
        for (rule, follow) in [
            (KEYWORDS, keywords.follow(&seen.keywords)),
            (LITERALS, literals.follow(&seen.literals)),
        ] {
            match follow {
                Follow::Kept => {}
                Follow::Again(policy) => policies.push((rule, policy)),
                Follow::Unknown => return setup.fix(path, text),
            }
        }
        if !policies.is_empty() {
            again.push((index, policies));
        }
    }
    let redone = again
        .into_par_iter()
        .map(|(index, policies)| {
            let mut settings = settings.clone();
            for (rule, policy) in policies {
                set_policy(&mut settings, rule, policy);
            }
            let piece = pieces.get(index).copied().unwrap_or("");
            let setup = Setup::of(settings, piece, Use::Format)?;
            Ok((index, format(&setup, index)?))
        })
        .collect::<Result<Vec<_>>>()?;
    for (index, result) in redone {
        if let Some(place) = results.get_mut(index) {
            *place = result;
        }
    }
    let mut fixed = String::with_capacity(text.len());
    let mut line = 0;
    for (piece, (result, _)) in pieces.iter().zip(results) {
        match result {
            Rewritten::Text(text) => fixed.push_str(&text),
            Rewritten::Unparsed(unparsed) => {
                return not_parsed(&setup, path, text, unparsed.later(line));
            }
            Rewritten::Refused(difference) => {
                return Ok(Rewritten::Refused(Difference::later(difference, line)));
            }
        }
        line += lines_of(piece);
    }
    Ok(Rewritten::Text(fixed))
}

fn lines_of(text: &str) -> usize {
    memchr::memchr_iter(b'\n', text.as_bytes()).count()
}

fn not_parsed(setup: &Setup, path: &Path, text: &str, piece: Unparsed) -> Result<Rewritten> {
    if text.len() > LARGEST_WHOLE || piece.too_large {
        return Ok(Rewritten::Unparsed(piece));
    }
    Ok(match setup.fix(path, text)? {
        Rewritten::Unparsed(whole) if !whole.has_line() => Rewritten::Unparsed(piece),
        whole => whole,
    })
}

fn cut(text: &str, syntax: Syntax) -> Vec<&str> {
    let mut pieces = Vec::new();
    let (mut start, mut depth, mut end, mut before) = (0, 0_usize, None, "");
    for token in Lexer::new(text, syntax) {
        if token.kind == Kind::Comment
            && let Some(ended) = end
            && !text.get(ended..token.start).unwrap_or("").contains('\n')
            && !token.text.contains('\n')
        {
            end = Some(token.start + token.text.len());
            continue;
        }
        if let Some(end) = end.take()
            && text.get(end..token.start).is_some_and(|gap| {
                let ends = gap.trim_start_matches([' ', '\t']);
                matches!(ends, "\n" | "\n\n" | "\r\n" | "\r\n\r\n")
            })
        {
            pieces.extend(text.get(start..token.start));
            start = token.start;
        }
        match (token.kind, token.text) {
            (Kind::Symbol, "(" | "[" | "{") => depth += 1,
            (Kind::Symbol, ")" | "]" | "}") => depth = depth.saturating_sub(1),
            (Kind::Symbol, ";") if depth == 0 && !before.ends_with('-') => {
                end = Some(token.start + 1);
            }
            _ => {}
        }
        before = token.text;
    }
    pieces.extend(text.get(start..));
    pieces
}

const KEYWORDS: &str = "capitalisation.keywords";
const LITERALS: &str = "capitalisation.literals";
const POLICY: &str = "capitalisation_policy";

fn set_policy(settings: &mut Settings, rule: &str, policy: &str) {
    let rules = settings
        .entry("rules".to_owned())
        .or_insert_with(|| Value::Map(HashMap::new()));
    if let Some(rules) = rules.as_map_mut()
        && let Some(rule) = rules
            .entry(rule.to_owned())
            .or_insert_with(|| Value::Map(HashMap::new()))
            .as_map_mut()
    {
        drop(rule.insert(POLICY.to_owned(), Value::String(policy.into())));
    }
}

enum Follow {
    Kept,
    Again(&'static str),
    Unknown,
}

struct Policy {
    possible: Option<Seen>,
}

impl Policy {
    fn of(settings: &Settings, rule: &str) -> Self {
        let chosen = settings
            .get("rules")
            .and_then(Value::as_map)
            .and_then(|rules| rules.get(rule))
            .and_then(Value::as_map)
            .and_then(|rule| rule.get(POLICY))
            .and_then(Value::as_string);
        Self {
            possible: chosen
                .is_none_or(|policy| policy == "consistent")
                .then_some(Seen::ANY),
        }
    }

    fn follow(&mut self, words: &[Seen]) -> Follow {
        let Some(possible) = self.possible.filter(|_| !words.is_empty()) else {
            return Follow::Kept;
        };
        if let Some(policy) = possible.policy() {
            return if words.iter().all(|word| word.follows(possible)) {
                Follow::Kept
            } else {
                Follow::Again(policy)
            };
        }
        if possible != Seen::ANY {
            return Follow::Unknown;
        }
        let mut left = possible;
        for word in words {
            let next = left.and(*word);
            if next == Seen::NONE {
                let chosen = left.or_upper();
                self.possible = Some(chosen);
                return chosen.policy().map_or(Follow::Unknown, Follow::Again);
            }
            left = next;
        }
        self.possible = Some(left);
        Follow::Kept
    }
}
