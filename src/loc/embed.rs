use std::sync::LazyLock;

use regex::bytes::Regex;

#[expect(
    clippy::expect_used,
    reason = "the patterns are constants exercised by the tests"
)]
fn compile(pattern: &str) -> Regex {
    Regex::new(pattern).expect("embedding pattern compiles")
}

pub(crate) static START_SCRIPT: LazyLock<Regex> =
    LazyLock::new(|| compile(r#"<script(?:.*type="(.*)")?.*?>"#));
pub(crate) static END_SCRIPT: LazyLock<Regex> = LazyLock::new(|| compile("</script>"));
pub(crate) static START_STYLE: LazyLock<Regex> =
    LazyLock::new(|| compile(r#"<style(?:.*lang="(.*)")?.*?>"#));
pub(crate) static END_STYLE: LazyLock<Regex> = LazyLock::new(|| compile("</style>"));
pub(crate) static START_TEMPLATE: LazyLock<Regex> =
    LazyLock::new(|| compile(r#"<template(?:.*lang="(.*)")?.*?>"#));
pub(crate) static END_TEMPLATE: LazyLock<Regex> = LazyLock::new(|| compile("</template>"));
pub(crate) static START_MARKDOWN: LazyLock<Regex> = LazyLock::new(|| compile(r"```\S+\s"));
pub(crate) static END_MARKDOWN: LazyLock<Regex> = LazyLock::new(|| compile(r"```\s?"));
pub(crate) static START_LF_BLOCK: LazyLock<Regex> = LazyLock::new(|| compile(r"\{="));
pub(crate) static END_LF_BLOCK: LazyLock<Regex> = LazyLock::new(|| compile("=}"));
pub(crate) static LF_TARGET: LazyLock<Regex> =
    LazyLock::new(|| compile(r"(?m)\btarget\s+(\w+)\s*($|;|\{)"));

#[derive(Debug, Clone, Copy)]
pub(crate) struct Capture<'a> {
    start: usize,
    text: &'a [u8],
}

impl<'a> Capture<'a> {
    pub(crate) const fn end(&self) -> usize {
        self.start + self.text.len()
    }

    pub(crate) const fn bytes(&self) -> &'a [u8] {
        self.text
    }
}

pub(crate) type Captures<'a> = Option<Vec<Capture<'a>>>;

pub(crate) fn save_captures<'a>(
    regex: &Regex,
    lines: &'a [u8],
    start: usize,
    end: usize,
) -> Captures<'a> {
    let found: Vec<Capture<'a>> = regex
        .captures(lines.get(start..end)?)?
        .iter()
        .flatten()
        .map(|cap| Capture {
            start: start + cap.start(),
            text: cap.as_bytes(),
        })
        .collect();
    (!found.is_empty()).then_some(found)
}

pub(crate) fn next_start(captures: &Captures<'_>, from: usize) -> Option<usize> {
    captures
        .iter()
        .flatten()
        .map(|cap| cap.start)
        .find(|start| *start >= from)
}

pub(crate) fn in_range<'s, 'a>(
    dataset: &'s [Capture<'a>],
    start: usize,
    end: usize,
) -> Option<impl Iterator<Item = &'s Capture<'a>>> {
    let pos = dataset.binary_search_by_key(&start, |cap| cap.start).ok()?;
    let first = dataset.get(pos)?;
    if first.end() > end {
        return None;
    }
    Some(
        dataset
            .get(pos..)
            .unwrap_or_default()
            .iter()
            .take_while(move |cap| cap.end() <= end),
    )
}
