use anyhow::{Context as _, Result};
use serde::{Deserialize, Serialize};

pub(crate) const MAX_PASSES: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Settled {
    Clean,
    Becomes { text: String, seen: Vec<u128> },
    Never,
    Left(String),
}

#[derive(Debug, Clone)]
pub(crate) struct Left(pub(crate) String);

impl std::fmt::Display for Left {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "the file {}", self.0)
    }
}

impl std::error::Error for Left {}

impl Settled {
    pub(crate) fn covers(&self, content: u128) -> bool {
        matches!(self, Self::Becomes { seen, .. } if seen.contains(&content))
    }

    pub(crate) fn known_for(self, content: u128) -> Self {
        match self {
            Self::Becomes { text, .. } if crate::cache::content(text.as_bytes()) == content => {
                Self::Clean
            }
            other => other,
        }
    }
}

pub(crate) struct Passes {
    texts: Vec<String>,
}

impl Passes {
    pub(crate) fn new(text: &str) -> Self {
        Self {
            texts: vec![text.to_owned()],
        }
    }

    pub(crate) fn latest(&self) -> &str {
        self.texts.last().map_or("", String::as_str)
    }

    pub(crate) fn original(&self) -> &str {
        self.texts.first().map_or("", String::as_str)
    }

    pub(crate) fn record(&mut self, output: String) -> Option<Settled> {
        let Some(start) = self.texts.iter().position(|text| *text == output) else {
            self.texts.push(output);
            return (self.texts.len() > MAX_PASSES).then_some(Settled::Never);
        };
        let cycle = self.texts.get(start..).unwrap_or_default();
        let chosen = cycle
            .iter()
            .min_by(|a, b| a.len().cmp(&b.len()).then_with(|| a.cmp(b)))
            .cloned()
            .unwrap_or(output);
        if self.texts.first() == Some(&chosen) {
            return Some(Settled::Clean);
        }
        Some(Settled::Becomes {
            text: chosen,
            seen: self
                .texts
                .iter()
                .map(|text| crate::cache::content(text.as_bytes()))
                .collect(),
        })
    }

    pub(crate) fn step(&mut self, output: Result<String>) -> Result<Option<Settled>> {
        let output = if self.texts.len() == 1 {
            output?
        } else {
            output.context("its formatted text could not be formatted again")?
        };
        Ok(self.record(output))
    }
}

pub(crate) fn settle(
    text: &str,
    mut format: impl FnMut(&str) -> Result<String>,
) -> Result<Settled> {
    match first(text, &mut format)? {
        Ok(first) => resume(text, first, format),
        Err(settled) => Ok(settled),
    }
}

pub(crate) fn first(
    text: &str,
    mut format: impl FnMut(&str) -> Result<String>,
) -> Result<Result<String, Settled>> {
    match format(text) {
        Ok(first) if first == text => Ok(Err(Settled::Clean)),
        Ok(first) => Ok(Ok(first)),
        Err(error) => match error.downcast::<Left>() {
            Ok(Left(reason)) => Ok(Err(Settled::Left(reason))),
            Err(error) => Err(error),
        },
    }
}

pub(crate) fn left(rel: &str, reason: &str) -> String {
    format!("{rel} {reason}, so it was left unformatted")
}

pub(crate) fn unchecked(reason: &str) -> String {
    format!("the file {reason}, so it was not checked")
}

pub(crate) fn resume(
    text: &str,
    first: String,
    mut format: impl FnMut(&str) -> Result<String>,
) -> Result<Settled> {
    let mut passes = Passes::new(text);
    let mut settled = passes.record(first);
    loop {
        if let Some(settled) = settled {
            return Ok(settled);
        }
        let output = format(passes.latest());
        settled = passes.step(output)?;
    }
}

pub(crate) fn unsettled(rel: &str) -> String {
    format!(
        "{rel} was left as it was: its formatter still changes its own output after {MAX_PASSES} runs"
    )
}

#[cfg(test)]
mod tests {
    use anyhow::bail;

    use super::{Left, MAX_PASSES, Settled, settle};

    fn by(table: &[(&str, &str)], text: &str) -> (Option<String>, usize) {
        let mut runs = 0;
        let settled = settle(text, |text| {
            runs += 1;
            Ok(table
                .iter()
                .find(|(from, _)| *from == text)
                .map_or(text, |(_, to)| to)
                .to_owned())
        });
        let settled = match settled {
            Ok(Settled::Clean) => Some(text.to_owned()),
            Ok(Settled::Becomes { text, .. }) => Some(text),
            Ok(Settled::Never | Settled::Left(_)) => None,
            Err(error) => panic!("{error:#}"),
        };
        (settled, runs)
    }

    #[test]
    fn a_clean_text_takes_one_run() {
        assert_eq!(by(&[], "a"), (Some("a".to_owned()), 1));
    }

    #[test]
    fn a_text_that_settles_late_becomes_the_settled_text() {
        let table = [("a", "b"), ("b", "c"), ("c", "d")];
        for from in ["a", "b", "c", "d"] {
            assert_eq!(by(&table, from).0.as_deref(), Some("d"), "from {from}");
        }
    }

    #[test]
    fn every_text_that_reaches_a_cycle_becomes_the_same_member() {
        let table = [("start", "ccc"), ("ccc", "bb"), ("bb", "aa"), ("aa", "ccc")];
        for from in ["start", "ccc", "bb", "aa"] {
            assert_eq!(by(&table, from).0.as_deref(), Some("aa"), "from {from}");
        }
    }

    #[test]
    fn a_text_that_never_settles_is_given_up_after_the_cap() {
        let mut runs = 0;
        let settled = settle("", |text| {
            runs += 1;
            Ok(format!("{text}x"))
        });
        assert!(matches!(settled, Ok(Settled::Never)), "{settled:?}");
        assert_eq!(runs, MAX_PASSES);
    }

    #[test]
    fn a_text_its_formatter_leaves_alone_keeps_the_reason() {
        let settled = settle("a", |_| Err(Left("is odd".to_owned()).into()));
        assert_eq!(settled.unwrap(), Settled::Left("is odd".to_owned()));
        let failed = settle("a", |text| {
            if text == "a" {
                return Ok("b".to_owned());
            }
            Err(Left("is odd".to_owned()).into())
        });
        assert!(failed.is_err(), "{failed:?}");
    }

    #[test]
    fn a_result_its_formatter_rejects_is_an_error() {
        let failed = settle("a", |text| {
            if text == "a" {
                return Ok("b".to_owned());
            }
            bail!("cannot parse")
        });
        assert_eq!(
            failed.map_err(|error| format!("{error:#}")),
            Err("its formatted text could not be formatted again: cannot parse".to_owned())
        );
    }
}
