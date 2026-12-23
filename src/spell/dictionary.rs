use std::borrow::Cow;

use typos::tokens::{Case, Identifier, Word};
use typos::{Dictionary, Status};
use typos_cli::config::Locale;
use typos_cli::dict::BuiltIn;
use unicase::UniCase;

#[path = "hash.rs"]
mod hash;

include!(concat!(env!("OUT_DIR"), "/spelling.rs"));

#[expect(
    clippy::large_include_file,
    reason = "the whole dictionary, smaller than as a static map"
)]
static ENTRIES: &str = include_str!(concat!(env!("OUT_DIR"), "/spelling.txt"));
static SLOTS: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/spelling.bin"));

pub(super) struct Spelling<'p> {
    configured: &'p dyn Dictionary,
    variants: BuiltIn,
    picks_variants: bool,
}

impl<'p> Spelling<'p> {
    pub(super) const fn new(configured: &'p dyn Dictionary, locale: Locale) -> Self {
        Self {
            configured,
            variants: BuiltIn::new(locale),
            picks_variants: locale.category().is_some(),
        }
    }

    fn in_locale(&self, corrections: Vec<String>) -> Vec<Cow<'static, str>> {
        if !self.picks_variants {
            return corrections.into_iter().map(Cow::Owned).collect();
        }
        let mut chained: Vec<Cow<'static, str>> = Vec::with_capacity(corrections.len());
        for correction in corrections {
            let word = Word::new_unchecked(&correction, Case::Lower, 0);
            match self.variants.correct_word(word).map(Status::into_owned) {
                Some(Status::Corrections(variants)) => chained.extend(variants),
                _ => chained.push(Cow::Owned(correction)),
            }
        }
        if chained.len() != 1 {
            chained.sort_unstable();
            chained.dedup();
        }
        chained
    }
}

impl Dictionary for Spelling<'_> {
    fn correct_ident<'s>(&'s self, ident: Identifier<'_>) -> Option<Status<'s>> {
        self.configured.correct_ident(ident).or_else(|| {
            matches!(ident.token(), "O_WRONLY" | "dBA" | "HashiCorp").then_some(Status::Valid)
        })
    }

    fn correct_word<'s>(&'s self, word: Word<'_>) -> Option<Status<'s>> {
        if let Some(status) = self.configured.correct_word(word) {
            return Some(status);
        }
        if word.case() == Case::None {
            return None;
        }
        let corrections = self
            .in_locale(corrections(word.token())?)
            .into_iter()
            .map(|correction| in_case(correction, word.case()))
            .collect();
        Some(Status::Corrections(corrections))
    }
}

fn corrections(word: &str) -> Option<Vec<String>> {
    if !WORD_LENGTHS.contains(&word.len()) {
        return None;
    }
    if word.is_ascii() {
        find(word)
    } else {
        find(&UniCase::unicode(word).to_folded_case())
    }
}

fn find(word: &str) -> Option<Vec<String>> {
    let (slots, _) = SLOTS.as_chunks::<4>();
    let hash::Place { slot, tag } = hash::place(word);
    let (before, from) = slots.split_at_checked(usize::try_from(slot).ok()?)?;
    from.iter()
        .chain(before)
        .map(|slot| u32::from_le_bytes(*slot))
        .take_while(|entry| *entry != 0)
        .filter(|entry| entry >> hash::OFFSET_BITS == tag)
        .find_map(|entry| {
            let offset = usize::try_from(entry & ((1 << hash::OFFSET_BITS) - 1)).ok()?;
            let line = ENTRIES.get(offset..)?.split('\n').next()?;
            let mut words = line.split(' ');
            let typo = words.next()?;
            if !typo.eq_ignore_ascii_case(word) {
                return None;
            }
            words.map(|edit| edited(typo, edit)).collect()
        })
}

fn edited(typo: &str, edit: &str) -> Option<String> {
    let (shared, middle) = edit.split_at_checked(2)?;
    let mut shared = shared.bytes().map(|count| usize::from(count - b'0'));
    let start = typo.get(..shared.next()?)?;
    let end = typo.get(typo.len() - shared.next()?..)?;
    Some([start, middle, end].concat())
}

fn in_case(mut correction: Cow<'static, str>, case: Case) -> Cow<'static, str> {
    match case {
        Case::Lower | Case::None => correction,
        Case::Upper if correction.is_ascii() => {
            correction.to_mut().make_ascii_uppercase();
            correction
        }
        Case::Upper => correction.to_uppercase().into(),
        Case::Title => {
            let mut chars = correction.chars();
            let first = chars.next().into_iter().flat_map(char::to_uppercase);
            first.chain(chars).collect::<String>().into()
        }
    }
}
