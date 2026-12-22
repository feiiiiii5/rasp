use std::sync::{LazyLock, OnceLock};

use aho_corasick::{AhoCorasick, MatchKind};
use grep_searcher::LineStep;
use serde::Deserialize;

use super::bytes::{contains, is_blank, span, tail, trim, trim_outer_lines, trim_start};
use super::embed::{
    Capture, Captures, END_LF_BLOCK, END_MARKDOWN, END_SCRIPT, END_STYLE, END_TEMPLATE, LF_TARGET,
    START_LF_BLOCK, START_MARKDOWN, START_SCRIPT, START_STYLE, START_TEMPLATE, in_range,
    next_start, save_captures,
};
use super::language::{Definition, Lang};
use super::stats::CodeStats;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Family {
    Plain,
    Markdown,
    Rust,
    LinguaFranca,
    Html,
}

#[derive(Debug)]
struct Specials {
    jupyter: Lang,
    lingua_franca: Lang,
    markdown: Lang,
    python: Lang,
    javascript: Lang,
    css: Lang,
    html: Lang,
    c: Lang,
}

static SPECIALS: LazyLock<Specials> = LazyLock::new(|| Specials {
    jupyter: Lang::named("Jupyter"),
    lingua_franca: Lang::named("LinguaFranca"),
    markdown: Lang::named("Markdown"),
    python: Lang::named("Python"),
    javascript: Lang::named("JavaScript"),
    css: Lang::named("Css"),
    html: Lang::named("Html"),
    c: Lang::named("C"),
});

#[derive(Debug)]
struct Matchers {
    def: &'static Definition,
    important: AhoCorasick,
    fortran: bool,
    family: Family,
    interesting: Option<[bool; 256]>,
}

fn family(key: &str) -> Family {
    match key {
        "Markdown" | "UnrealDeveloperMarkdown" => Family::Markdown,
        "Rust" => Family::Rust,
        "LinguaFranca" => Family::LinguaFranca,
        "Html" | "RubyHtml" | "Svelte" | "Vue" | "GlimmerJs" | "GlimmerTs" => Family::Html,
        _ => Family::Plain,
    }
}

fn token_starts(def: &Definition, family: Family) -> Option<[bool; 256]> {
    let pairs = def
        .multi_line_comments
        .iter()
        .chain(def.nested_comments)
        .chain(def.quotes)
        .chain(def.verbatim_quotes)
        .chain(def.doc_quotes)
        .flat_map(|(open, close)| [*open, *close]);
    let triggers: &[&str] = match family {
        Family::Plain => &[],
        Family::Markdown => &["`"],
        Family::LinguaFranca => &["{"],
        Family::Html => &["<"],
        Family::Rust => &["/", " ", "\t", "\n", "\x0b", "\x0c", "\r"],
    };
    let mut table = [false; 256];
    for token in def
        .line_comments
        .iter()
        .copied()
        .chain(pairs)
        .chain(["\\"])
        .chain(triggers.iter().copied())
    {
        let first = *token.as_bytes().first()?;
        if first.is_ascii_whitespace() && family != Family::Rust {
            return None;
        }
        *table.get_mut(usize::from(first))? = true;
    }
    Some(table)
}

fn build_matchers(lang: Lang) -> Option<Matchers> {
    let def = lang.def();
    let important = AhoCorasick::builder()
        .match_kind(MatchKind::LeftmostLongest)
        .build(def.important_syntax)
        .ok()?;
    Some(Matchers {
        def,
        important,
        fortran: matches!(def.key, "FortranModern" | "FortranLegacy"),
        family: family(def.key),
        interesting: token_starts(def, family(def.key)),
    })
}

fn matchers(lang: Lang) -> Option<&'static Matchers> {
    static CACHE: LazyLock<Vec<OnceLock<Option<Matchers>>>> =
        LazyLock::new(|| Lang::all().map(|_| OnceLock::new()).collect());
    CACHE
        .get(lang.index())?
        .get_or_init(|| build_matchers(lang))
        .as_ref()
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Options {
    pub(crate) doc_strings_as_comments: bool,
}

enum Context {
    Markdown { balanced: bool, lang: Lang },
    Rust,
    LinguaFranca,
    Html { lang: Lang },
}

struct Child {
    context: Context,
    end: usize,
    stats: CodeStats,
}

enum Analysis {
    Normal(bool),
    Child(Child),
}

enum Cache<'a> {
    None,
    Markdown(Vec<Capture<'a>>),
    Rust,
    LinguaFranca(Vec<Capture<'a>>),
    Html {
        script: Captures<'a>,
        style: Captures<'a>,
        template: Captures<'a>,
    },
}

impl<'a> Cache<'a> {
    fn build(family: Family, lines: &'a [u8], start: usize, end: usize) -> Self {
        match family {
            Family::Plain => Self::None,
            Family::Rust => Self::Rust,
            Family::Markdown => {
                save_captures(&START_MARKDOWN, lines, start, end).map_or(Self::None, Self::Markdown)
            }
            Family::LinguaFranca => save_captures(&START_LF_BLOCK, lines, start, end)
                .map_or(Self::None, Self::LinguaFranca),
            Family::Html => {
                let script = save_captures(&START_SCRIPT, lines, start, end);
                let style = save_captures(&START_STYLE, lines, start, end);
                let template = save_captures(&START_TEMPLATE, lines, start, end);
                if script.is_none() && style.is_none() && template.is_none() {
                    Self::None
                } else {
                    Self::Html {
                        script,
                        style,
                        template,
                    }
                }
            }
        }
    }

    fn next_embed(&self, from: usize) -> Option<usize> {
        let Self::Html {
            script,
            style,
            template,
        } = self
        else {
            return None;
        };
        [script, style, template]
            .into_iter()
            .filter_map(|captures| next_start(captures, from))
            .min()
    }
}

struct Syntax {
    m: &'static Matchers,
    quote: Option<&'static str>,
    quote_is_doc: bool,
    quote_is_verbatim: bool,
    stack: Vec<&'static str>,
    lf_target: Option<Lang>,
    options: Options,
}

fn lossy(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn starts(window: &[u8], token: &str) -> bool {
    window.starts_with(token.as_bytes())
}

impl Syntax {
    const fn is_plain(&self) -> bool {
        self.quote.is_none() && self.stack.is_empty()
    }

    fn lf_target(&self) -> Lang {
        self.lf_target.unwrap_or(SPECIALS.lingua_franca)
    }

    fn single_line(&self, line: &[u8], stats: &mut CodeStats) -> bool {
        if !self.is_plain() {
            return false;
        }
        if trim(line).is_empty() {
            stats.blanks += 1;
            return true;
        }
        if self.m.important.is_match(line) {
            return false;
        }
        if self.m.def.literate || self.m.def.line_comments.iter().any(|c| starts(line, c)) {
            stats.comments += 1;
        } else {
            stats.code += 1;
        }
        true
    }

    fn line_comment(&self, window: &[u8]) -> bool {
        self.is_plain() && self.m.def.line_comments.iter().any(|c| starts(window, c))
    }

    fn end_of_quote(&mut self, window: &[u8]) -> Option<usize> {
        if let Some(quote) = self.quote
            && starts(window, quote)
        {
            self.quote = None;
            return Some(quote.len());
        }
        if self.quote_is_verbatim {
            return None;
        }
        if window.starts_with(b"\\\\") {
            return Some(2);
        }
        if window.starts_with(b"\\")
            && self
                .m
                .def
                .quotes
                .iter()
                .any(|(open, _)| starts(tail(window, 1), open))
        {
            return Some(2);
        }
        None
    }

    fn end_of_multi_line(&mut self, window: &[u8]) -> Option<usize> {
        let last = *self.stack.last()?;
        if !starts(window, last) {
            return None;
        }
        _ = self.stack.pop();
        Some(last.len())
    }

    fn quote_start(&mut self, window: &[u8]) -> Option<usize> {
        if !self.stack.is_empty() {
            return None;
        }
        let def = self.m.def;
        let groups = [
            (def.doc_quotes, true, false),
            (def.verbatim_quotes, false, true),
            (def.quotes, false, false),
        ];
        for (pairs, doc, verbatim) in groups {
            if let Some((open, close)) = pairs.iter().find(|(open, _)| starts(window, open)) {
                self.quote = Some(close);
                self.quote_is_doc = doc;
                self.quote_is_verbatim = verbatim;
                return Some(open.len());
            }
        }
        None
    }

    fn multi_line_start(&mut self, window: &[u8]) -> Option<usize> {
        if self.quote.is_some() {
            return None;
        }
        let def = self.m.def;
        for &(open, close) in def.multi_line_comments.iter().chain(def.nested_comments) {
            if starts(window, open) {
                if self.stack.is_empty()
                    || def.nested
                    || def.nested_comments.contains(&(open, close))
                {
                    self.stack.push(close);
                }
                return Some(open.len());
            }
        }
        None
    }

    fn line_is_comment(&self, line: &[u8], started_in_comments: bool) -> bool {
        let def = self.m.def;
        let trimmed = trim(line);
        if self.quote.is_some() {
            return self.quote_is_doc && self.options.doc_strings_as_comments;
        }
        if started_in_comments
            && def
                .doc_quotes
                .iter()
                .any(|(_, close)| contains(line, close.as_bytes()))
        {
            return true;
        }
        let whole_line = def.line_comments.iter().any(|c| starts(trimmed, c))
            || def
                .any_multi_line_comments
                .iter()
                .any(|(open, close)| starts(trimmed, open) && trimmed.ends_with(close.as_bytes()));
        if whole_line || started_in_comments {
            return true;
        }
        self.stack.last().is_some_and(|last| {
            def.any_multi_line_comments
                .iter()
                .any(|(open, close)| close == last && starts(trimmed, open))
        })
    }

    fn next_interesting(&self, lines: &[u8], from: usize, end: usize) -> Option<usize> {
        let Some(table) = &self.m.interesting else {
            return Some(from);
        };
        span(lines, from, end)
            .iter()
            .position(|b| table.get(usize::from(*b)).copied().unwrap_or(true))
            .map(|offset| from + offset)
    }

    fn multi_line(&mut self, lines: &[u8], start: usize, end: usize) -> Analysis {
        let mut ended_with_comments = false;
        let cache = Cache::build(self.m.family, lines, start, end);
        let mut i = start;
        while i < end {
            let next = self.next_interesting(lines, i, end);
            let Some(next) = next.into_iter().chain(cache.next_embed(i)).min() else {
                break;
            };
            i = next;
            let window = tail(lines, i);
            if is_blank(window) {
                break;
            }
            ended_with_comments = false;
            if let Some(len) = self
                .end_of_quote(window)
                .or_else(|| self.end_of_multi_line(window))
            {
                ended_with_comments = true;
                i += len;
                continue;
            }
            if self.quote.is_some() {
                i += 1;
                continue;
            }
            if let Some(child) = self.context(lines, i, end, &cache) {
                return Analysis::Child(child);
            }
            if let Some(len) = self
                .quote_start(window)
                .or_else(|| self.multi_line_start(window))
            {
                i += len;
                continue;
            }
            if self.line_comment(window) {
                ended_with_comments = true;
                break;
            }
            i += 1;
        }
        Analysis::Normal(ended_with_comments)
    }

    fn context(&self, lines: &[u8], start: usize, end: usize, cache: &Cache<'_>) -> Option<Child> {
        if !self.is_plain() {
            return None;
        }
        let options = self.options;
        match cache {
            Cache::None => None,
            Cache::Markdown(starts) => markdown_block(lines, start, end, starts, options),
            Cache::Rust => rust_docs(lines, start, options),
            Cache::LinguaFranca(starts) => {
                let opening = in_range(starts, start, end)?.next()?;
                let start_of_code = opening.end();
                let end_of_code = END_LF_BLOCK
                    .find(tail(lines, start_of_code))
                    .map_or(lines.len(), |fence| start_of_code + fence.start());
                let block = span(lines, start_of_code, end_of_code);
                Some(Child {
                    context: Context::LinguaFranca,
                    end: end_of_code,
                    stats: parse(self.lf_target(), trim_outer_lines(block), options),
                })
            }
            Cache::Html {
                script,
                style,
                template,
            } => html_block(lines, start, end, [script, style, template], options),
        }
    }
}

fn markdown_block(
    lines: &[u8],
    start: usize,
    end: usize,
    starts: &[Capture<'_>],
    options: Options,
) -> Option<Child> {
    if !contains(span(lines, start, end), b"```") {
        return None;
    }
    let opening = in_range(starts, start, end)?.next()?;
    let start_of_code = opening.end();
    let closing = END_MARKDOWN.find(tail(lines, start_of_code));
    let end_of_code = closing.map_or(lines.len(), |fence| start_of_code + fence.start());
    let end_of_block = closing.map_or(lines.len(), |fence| start_of_code + fence.end());
    let identifier = tail(trim(opening.bytes()), 3);
    let lang = identifier
        .split(|b| *b == b',')
        .find_map(|name| Lang::parse(&lossy(name)))?;
    Some(Child {
        context: Context::Markdown {
            balanced: closing.is_some(),
            lang,
        },
        end: end_of_block,
        stats: parse(lang, trim(span(lines, start_of_code, end_of_code)), options),
    })
}

fn rust_docs(lines: &[u8], start: usize, options: Options) -> Option<Child> {
    let rest = trim_start(tail(lines, start));
    let marker: &[u8] = if rest.starts_with(b"///") {
        b"///"
    } else if rest.starts_with(b"//!") {
        b"//!"
    } else {
        return None;
    };
    let mut stepper = LineStep::new(b'\n', start, lines.len());
    let mut markdown = Vec::new();
    let mut end_of_block = lines.len();
    while let Some((line_start, line_end)) = stepper.next(lines) {
        if trim_start(tail(lines, line_start)).starts_with(marker) {
            let line = trim_start(span(lines, line_start, line_end));
            markdown.extend_from_slice(tail(line, 3));
            end_of_block = line_end;
        } else {
            end_of_block = line_start;
            break;
        }
    }
    Some(Child {
        context: Context::Rust,
        end: end_of_block,
        stats: parse(SPECIALS.markdown, trim(&markdown), options),
    })
}

fn html_block<'a>(
    lines: &[u8],
    start: usize,
    end: usize,
    [script, style, template]: [&Captures<'a>; 3],
    options: Options,
) -> Option<Child> {
    let found = |captures: &Captures<'a>| -> Option<Vec<Capture<'a>>> {
        captures
            .as_deref()
            .and_then(|set| in_range(set, start, end))
            .map(|caps| caps.copied().collect::<Vec<_>>())
    };
    let (caps, closing, lang) = if let Some(caps) = found(script) {
        let lang = caps
            .get(1)
            .and_then(|m| Lang::from_mime(&lossy(trim(m.bytes()))))
            .unwrap_or(SPECIALS.javascript);
        (caps, &*END_SCRIPT, lang)
    } else if let Some(caps) = found(style) {
        let lang = caps
            .get(1)
            .and_then(|m| Lang::parse(&lossy(trim(m.bytes())).to_lowercase()))
            .unwrap_or(SPECIALS.css);
        (caps, &*END_STYLE, lang)
    } else {
        let caps = found(template)?;
        let lang = caps
            .get(1)
            .and_then(|m| Lang::parse(&lossy(trim(m.bytes())).to_lowercase()))
            .unwrap_or(SPECIALS.html);
        (caps, &*END_TEMPLATE, lang)
    };
    let start_of_code = caps.first()?.end();
    let end_of_code = start_of_code + closing.find(tail(lines, start_of_code))?.start();
    let contents = span(lines, start_of_code, end_of_code);
    if trim(contents).is_empty() {
        return None;
    }
    Some(Child {
        context: Context::Html { lang },
        end: end_of_code,
        stats: parse(lang, trim_outer_lines(contents), options),
    })
}

fn parse_lines(lines: &[u8], mut stats: CodeStats, mut syntax: Syntax) -> CodeStats {
    let mut stepper = LineStep::new(b'\n', 0, lines.len());
    let fortran = syntax.m.fortran;
    let literate = syntax.m.def.literate;
    let doc_strings = syntax.options.doc_strings_as_comments;
    while let Some((start, end)) = stepper.next(lines) {
        let raw = span(lines, start, end);
        let line = if fortran { raw } else { trim(raw) };
        if syntax.single_line(line, &mut stats) {
            continue;
        }
        let started_in_comments = !syntax.stack.is_empty()
            || (doc_strings && syntax.quote.is_some() && syntax.quote_is_doc);
        let ended_with_comments = match syntax.multi_line(lines, start, end) {
            Analysis::Normal(ended) => ended,
            Analysis::Child(child) => {
                let blob = match child.context {
                    Context::Markdown { balanced, lang } => {
                        stats.comments += if balanced { 2 } else { 1 };
                        lang
                    }
                    Context::Rust => SPECIALS.markdown,
                    Context::LinguaFranca => syntax.lf_target(),
                    Context::Html { lang } => {
                        stats.code += 1;
                        lang
                    }
                };
                stats.blobs.entry(blob).or_default().add(&child.stats);
                stepper = LineStep::new(b'\n', child.end, lines.len());
                continue;
            }
        };
        _ = ended_with_comments;
        if literate || syntax.line_is_comment(line, started_in_comments) {
            stats.comments += 1;
        } else {
            stats.code += 1;
        }
    }
    stats
}

fn simple_count(text: &[u8], m: &Matchers, stats: &mut CodeStats) {
    let mut rest = text;
    while !rest.is_empty() {
        let cut = memchr::memchr(b'\n', rest).map_or(rest.len(), |i| i + 1);
        let (raw, next) = rest.split_at_checked(cut).unwrap_or((rest, &[]));
        rest = next;
        let line = if m.fortran { raw } else { trim(raw) };
        if trim(line).is_empty() {
            stats.blanks += 1;
        } else if m.def.literate || m.def.line_comments.iter().any(|c| starts(line, c)) {
            stats.comments += 1;
        } else {
            stats.code += 1;
        }
    }
}

fn lf_target(text: &[u8]) -> Option<Lang> {
    let name = LF_TARGET.captures(text)?.get(1)?.as_bytes();
    if name == b"CCpp" {
        Some(SPECIALS.c)
    } else {
        Lang::from_name(&lossy(name))
    }
}

pub(crate) fn parse(lang: Lang, text: &[u8], options: Options) -> CodeStats {
    if lang == SPECIALS.jupyter {
        return parse_jupyter(text, options).unwrap_or_default();
    }
    let Some(m) = matchers(lang) else {
        return CodeStats::default();
    };
    let syntax = Syntax {
        m,
        quote: None,
        quote_is_doc: false,
        quote_is_verbatim: false,
        stack: Vec::new(),
        lf_target: if lang == SPECIALS.lingua_franca {
            lf_target(text)
        } else {
            None
        },
        options,
    };
    let split = m.important.find(text).and_then(|found| {
        text.get(..=found.start())?
            .iter()
            .rev()
            .position(|c| *c == b'\n')
            .filter(|p| *p != 0)
            .map(|p| found.start() - p)
    });
    let Some((skippable, rest)) = split.and_then(|end| text.split_at_checked(end + 1)) else {
        return parse_lines(text, CodeStats::default(), syntax);
    };
    let mut stats = parse_lines(rest, CodeStats::default(), syntax);
    simple_count(skippable, m, &mut stats);
    stats
}

#[derive(Deserialize)]
struct Notebook {
    cells: Vec<Cell>,
    metadata: NotebookMetadata,
}

#[derive(Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum CellType {
    Markdown,
    Code,
}

#[derive(Deserialize)]
struct Cell {
    cell_type: CellType,
    source: Vec<String>,
}

#[derive(Deserialize)]
struct NotebookMetadata {
    kernelspec: serde_json::Value,
    language_info: serde_json::Value,
}

fn parse_jupyter(json: &[u8], options: Options) -> Option<CodeStats> {
    let notebook: Notebook = serde_json::from_slice(json).ok()?;
    let lang = notebook
        .metadata
        .kernelspec
        .get("language")
        .and_then(serde_json::Value::as_str)
        .and_then(Lang::parse)
        .or_else(|| {
            notebook
                .metadata
                .language_info
                .get("file_extension")
                .and_then(serde_json::Value::as_str)
                .and_then(Lang::from_extension)
        })
        .unwrap_or(SPECIALS.python);
    let mut total = CodeStats::default();
    for cell in &notebook.cells {
        let cell_lang = match cell.cell_type {
            CellType::Markdown => SPECIALS.markdown,
            CellType::Code => lang,
        };
        let stats = parse(cell_lang, cell.source.concat().as_bytes(), options);
        total.blobs.entry(cell_lang).or_default().add(&stats);
        total.add(&stats);
    }
    Some(total)
}

pub(crate) fn decode(bytes: Vec<u8>) -> Vec<u8> {
    match bytes.as_slice() {
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8_lossy(rest).into_owned().into_bytes(),
        [0xFF, 0xFE, rest @ ..] => utf16(rest, u16::from_le_bytes),
        [0xFE, 0xFF, rest @ ..] => utf16(rest, u16::from_be_bytes),
        _ => bytes,
    }
}

fn utf16(bytes: &[u8], read: fn([u8; 2]) -> u16) -> Vec<u8> {
    let units = bytes.chunks(2).map(|pair| match pair {
        [a, b] => read([*a, *b]),
        _ => 0xFFFD,
    });
    char::decode_utf16(units)
        .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect::<String>()
        .into_bytes()
}

#[cfg(test)]
mod tests {
    use super::{Options, parse};
    use crate::loc::language::Lang;

    fn counts(key: &str, text: &str) -> (usize, usize, usize) {
        let stats = parse(
            Lang::named(key),
            text.as_bytes(),
            Options {
                doc_strings_as_comments: false,
            },
        )
        .summarise();
        (stats.code, stats.comments, stats.blanks)
    }

    #[test]
    fn nested_and_string_comments() {
        let text = "/* a /* b */ c */\nlet s = \"// no\";\n\nfn x() {} // tail\n";
        assert_eq!(counts("Rust", text), (2, 1, 1), "rust");
    }

    #[test]
    fn markdown_code_blocks_count_as_children() {
        let text = "# Title\n\n```rust\nfn main() {}\n// c\n```\n";
        let stats = parse(
            Lang::named("Markdown"),
            text.as_bytes(),
            Options {
                doc_strings_as_comments: false,
            },
        );
        assert_eq!(stats.blobs.len(), 1, "one child");
        assert_eq!(counts("Markdown", text), (1, 4, 1), "summary");
    }
}
