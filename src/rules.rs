use std::cell::LazyCell;
use std::sync::LazyLock;

use aho_corasick::{AhoCorasick, MatchKind};
use regex::Regex;

use crate::comments;
use crate::config::{Config, Preset, RuleSetting};
use crate::diagnostic::{Finding, Severity};
use crate::lang::Lang;

#[derive(Debug)]
pub(crate) struct FileCtx<'a> {
    pub(crate) path: &'a str,
    pub(crate) text: &'a str,
    pub(crate) lang: Lang,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Meta {
    pub(crate) id: &'static str,
    pub(crate) summary: &'static str,
    pub(crate) recommended: Severity,
    pub(crate) strict: Severity,
    pub(crate) fixable: bool,
}

pub(crate) const CATALOG: &[Meta] = &[
    Meta {
        id: "no-em-dash",
        summary: "Forbids the em-dash character (U+2014) in code, docs and strings",
        recommended: Severity::Warn,
        strict: Severity::Error,
        fixable: true,
    },
    Meta {
        id: "no-comments",
        summary: "Forbids code comments in every language, except machine-read directives and license blocks",
        recommended: Severity::Off,
        strict: Severity::Error,
        fixable: false,
    },
    Meta {
        id: "secrets",
        summary: "Finds committed API keys, tokens and private keys",
        recommended: Severity::Error,
        strict: Severity::Error,
        fixable: false,
    },
    Meta {
        id: "conflict-markers",
        summary: "Finds leftover git merge conflict markers",
        recommended: Severity::Error,
        strict: Severity::Error,
        fixable: false,
    },
    Meta {
        id: "invisible-unicode",
        summary: "Finds bidi control and zero-width characters (Trojan Source)",
        recommended: Severity::Error,
        strict: Severity::Error,
        fixable: true,
    },
    Meta {
        id: "debug-leftovers",
        summary: "Finds console.log, debugger, dbg!, breakpoint() and pdb leftovers",
        recommended: Severity::Warn,
        strict: Severity::Error,
        fixable: false,
    },
    Meta {
        id: "trailing-whitespace",
        summary: "Finds spaces and tabs at the end of lines",
        recommended: Severity::Warn,
        strict: Severity::Error,
        fixable: true,
    },
    Meta {
        id: "final-newline",
        summary: "Requires text files to end with exactly one newline",
        recommended: Severity::Warn,
        strict: Severity::Error,
        fixable: true,
    },
    Meta {
        id: "no-crlf",
        summary: "Forbids Windows CRLF line endings",
        recommended: Severity::Off,
        strict: Severity::Error,
        fixable: true,
    },
    Meta {
        id: "max-lines",
        summary: "Keeps files under a line budget (option: max, default 800)",
        recommended: Severity::Off,
        strict: Severity::Warn,
        fixable: false,
    },
    Meta {
        id: "max-file-size",
        summary: "Keeps text files under a byte budget (option: max_bytes, default 1 MiB)",
        recommended: Severity::Warn,
        strict: Severity::Error,
        fixable: false,
    },
    Meta {
        id: "json-syntax",
        summary: "Reports JSON files that do not parse",
        recommended: Severity::Error,
        strict: Severity::Error,
        fixable: false,
    },
    Meta {
        id: "toml-syntax",
        summary: "Reports TOML files that do not parse",
        recommended: Severity::Error,
        strict: Severity::Error,
        fixable: false,
    },
    Meta {
        id: "lockfile-conflict",
        summary: "Reports directories with lockfiles from more than one package manager",
        recommended: Severity::Error,
        strict: Severity::Error,
        fixable: false,
    },
    Meta {
        id: "todo-comments",
        summary: "Finds TODO, FIXME, XXX and HACK markers",
        recommended: Severity::Off,
        strict: Severity::Warn,
        fixable: false,
    },
    Meta {
        id: "no-smart-quotes",
        summary: "Forbids curly quotes in code files",
        recommended: Severity::Off,
        strict: Severity::Warn,
        fixable: true,
    },
];

pub(crate) const ENGINE_FAMILIES: &[&str] = &[
    "actionlint",
    "buf",
    "checkstyle",
    "clang-tidy",
    "clippy",
    "dart",
    "gomod",
    "govet",
    "hadolint",
    "ktlint",
    "links",
    "mago",
    "pmd",
    "rubocop",
    "rustc",
    "shellcheck",
    "sqruff",
    "swiftlint",
    "tflint",
    "typos",
];

pub(crate) fn is_known(id: &str, custom: &[&str]) -> bool {
    id.contains('/') || meta(id).is_some() || ENGINE_FAMILIES.contains(&id) || custom.contains(&id)
}

pub(crate) fn unknown(id: &str, place: &str, candidates: &[&str]) -> String {
    let closest = candidates
        .iter()
        .map(|candidate| (strsim::jaro_winkler(id, candidate), *candidate))
        .filter(|(score, _)| *score > 0.8)
        .max_by(|a, b| a.0.total_cmp(&b.0));
    let hint = closest.map_or_default(|(_, candidate)| format!(" (did you mean `{candidate}`?)"));
    format!("unknown rule `{id}`{place}{hint}; run `rasp rules` to list them")
}

pub(crate) fn unknown_message(id: &str, place: &str, custom: &[&str]) -> Option<String> {
    if is_known(id, custom) {
        return None;
    }
    let candidates: Vec<&str> = CATALOG
        .iter()
        .map(|meta| meta.id)
        .chain(ENGINE_FAMILIES.iter().copied())
        .chain(custom.iter().copied())
        .collect();
    Some(unknown(id, place, &candidates))
}

pub(crate) fn check_ids<'a>(
    ids: impl IntoIterator<Item = &'a String>,
    place: &str,
    custom: &[&str],
) -> anyhow::Result<()> {
    if let Some(message) = ids
        .into_iter()
        .find_map(|id| unknown_message(id, place, custom))
    {
        anyhow::bail!("{message}");
    }
    Ok(())
}

pub(crate) fn meta(id: &str) -> Option<&'static Meta> {
    CATALOG.iter().find(|meta| meta.id == id)
}

pub(crate) fn base_level(config: &Config, meta: &Meta) -> Severity {
    if let Some(level) = config.setting(meta.id).and_then(RuleSetting::level) {
        return level;
    }
    match config.preset {
        Preset::Recommended => meta.recommended,
        Preset::Strict => meta.strict,
        Preset::None => Severity::Off,
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Options {
    pub(crate) max_lines: usize,
    pub(crate) max_bytes: u64,
    pub(crate) comment_allow: Vec<Regex>,
    pub(crate) debug_allow_paths: Vec<String>,
}

impl Options {
    pub(crate) fn from_config(config: &Config) -> Self {
        Self::from_tables(|rule| config.setting(rule).and_then(RuleSetting::options))
    }

    pub(crate) fn from_tables<'a>(tables: impl Fn(&str) -> Option<&'a toml::Table>) -> Self {
        let int_option = |rule: &str, key: &str| {
            tables(rule)
                .and_then(|options| options.get(key))
                .and_then(toml::Value::as_integer)
        };
        let comment_allow = tables("no-comments")
            .and_then(|options| options.get("allow"))
            .and_then(toml::Value::as_array)
            .map_or_default(|values| {
                values
                    .iter()
                    .filter_map(toml::Value::as_str)
                    .filter_map(|p| Regex::new(p).ok())
                    .collect()
            });
        let debug_allow_paths = tables("debug-leftovers")
            .and_then(|options| options.get("allow_paths"))
            .and_then(toml::Value::as_array)
            .map_or_default(|values| {
                values
                    .iter()
                    .filter_map(toml::Value::as_str)
                    .map(str::to_owned)
                    .collect()
            });
        Self {
            max_lines: int_option("max-lines", "max")
                .and_then(|v| usize::try_from(v).ok())
                .unwrap_or(800),
            max_bytes: int_option("max-file-size", "max_bytes")
                .and_then(|v| u64::try_from(v).ok())
                .unwrap_or(1 << 20),
            comment_allow,
            debug_allow_paths,
        }
    }
}

const DIRECTIVES: &[&str] = &[
    "^#!",
    "^SPDX-[A-Za-z-]+:",
    r"^@(license|preserve|generated|jsx|jsxImportSource|jsxRuntime|refresh|vitest-environment|jest-environment|flow|format|noflip)\b",
    "^(eslint|eslint-disable|eslint-enable|eslint-disable-next-line|eslint-disable-line|global|globals|jshint|jscs|istanbul|c8|v8|tslint|prettier-ignore|biome-ignore|biome-ignore-all|biome-ignore-start|biome-ignore-end|oxlint-disable|oxlint-enable|deno-lint-ignore|deno-fmt-ignore|dprint-ignore|rasp-ignore|stylelint-disable|stylelint-enable|webpackChunkName|webpackIgnore|@vite-ignore|markdownlint-disable|markdownlint-enable|markdownlint-capture|markdownlint-restore|cspell:|spell-checker:|typos:)",
    r"^@ts-(ignore|expect-error|nocheck|check)\b",
    r"^<reference\s",
    r"^/\s*<reference\s",
    r"^(noqa|type:\s*ignore|pyright:|mypy:|ruff:|fmt:\s*(off|on|skip)|isort:|pylint:|pragma:|nosec|nosemgrep)",
    r"^-\*-.*-\*-$",
    "^(frozen_string_literal|encoding|coding)[:=]",
    r"^(go:|nolint|lint:ignore|\+build)",
    "^(rustfmt::skip|clippy::)",
    r"^(shellcheck\s|editorconfig-checker-|yaml-language-server:|zizmor:|swift-tools-version|swiftlint:|swift-format|syntax=|escape=|check=)",
    r"^(tflint-ignore|trivy:ignore|checkov:skip|kics-scan|hadolint\s)",
    r"^(region|endregion)\b",
    r"^(This file is automatically @generated|It is not intended for manual editing|Code generated .* DO NOT EDIT\.?$)",
];

static DIRECTIVE_SET: LazyLock<regex::RegexSet> =
    LazyLock::new(|| regex::RegexSet::new(DIRECTIVES).unwrap_or_else(|_| regex::RegexSet::empty()));

fn directive(body: &str) -> bool {
    if body.starts_with("/*!") || body.starts_with("#!") {
        return true;
    }
    let inner = body
        .trim_start_matches("<!--")
        .trim_end_matches("-->")
        .trim_start_matches(['/', '*', '#', '-', ';', '!', ' ', '\t'])
        .trim_end_matches(['*', '/', ' ', '\t'])
        .trim();
    DIRECTIVE_SET.is_match(inner)
}

pub(crate) fn no_comments(ctx: &FileCtx<'_>, options: &Options, out: &mut Vec<Finding>) {
    for comment in comments::find(ctx.text, ctx.lang) {
        if directive(&comment.body)
            || options
                .comment_allow
                .iter()
                .any(|re| re.is_match(&comment.body))
        {
            continue;
        }
        let first = comment.body.lines().next().unwrap_or("");
        let preview: String = first.chars().take(60).collect();
        out.push(Finding::new(
            comment.start,
            comment.end,
            format!("comment found: {preview}"),
        ));
    }
}

const EM_DASH: &str = "\u{2014}";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    Comment,
    Prose,
    Code,
    Value,
}

struct Places {
    lexed: comments::Lexed,
    yaml_blocks: Vec<std::ops::Range<usize>>,
    outside: Place,
}

impl Places {
    fn new(ctx: &FileCtx<'_>) -> Self {
        let extension = std::path::Path::new(ctx.path).extension();
        let outside = match ctx.lang {
            Lang::Markdown => Place::Prose,
            Lang::Text
                if extension.is_some_and(|ext| {
                    ["txt", "rst", "adoc"]
                        .iter()
                        .any(|prose| ext.eq_ignore_ascii_case(prose))
                }) =>
            {
                Place::Prose
            }
            lang if lang.is_code() => Place::Code,
            _ => Place::Value,
        };
        Self {
            lexed: comments::lex(ctx.text, ctx.lang),
            yaml_blocks: if ctx.lang == Lang::Yaml {
                yaml_blocks(ctx.text)
            } else {
                Vec::new()
            },
            outside,
        }
    }

    fn at(&self, at: usize) -> Place {
        let after = self.yaml_blocks.partition_point(|block| block.start <= at);
        let in_block = self
            .yaml_blocks
            .get(..after)
            .and_then(<[_]>::last)
            .is_some_and(|block| block.contains(&at));
        if in_block || self.lexed.in_string(at) {
            Place::Value
        } else if self.lexed.comment_at(at).is_some() {
            Place::Comment
        } else {
            self.outside
        }
    }
}

fn opens_yaml_block(line: &str) -> bool {
    let code = line.split(" #").next().unwrap_or(line);
    let last = code.split_whitespace().next_back().unwrap_or("");
    !code.trim_start().starts_with('#')
        && last.starts_with(['|', '>'])
        && last
            .chars()
            .skip(1)
            .all(|c| c.is_ascii_digit() || matches!(c, '+' | '-'))
}

fn yaml_blocks(text: &str) -> Vec<std::ops::Range<usize>> {
    let mut blocks = Vec::new();
    let mut open: Option<(usize, usize)> = None;
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        let mut rest = line.trim_start_matches(' ');
        let indent = line.len() - rest.len();
        if let Some((start, parent)) = open
            && !line.trim().is_empty()
            && indent <= parent
        {
            blocks.push(start..offset);
            open = None;
        }
        offset += line.len();
        if open.is_none() && opens_yaml_block(line) {
            let mut parent = indent;
            while let Some(item) = rest.strip_prefix("- ").map(str::trim_start)
                && !item.starts_with(['|', '>'])
            {
                parent += rest.len() - item.len();
                rest = item;
            }
            open = Some((offset, parent));
        }
    }
    blocks.extend(open.map(|(start, _)| start..text.len()));
    blocks
}

static KEPT_IN_PROSE: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(
        r"(?ms)^[ \t>]*```.*?(?:^[ \t>]*```|\z)|^[ \t>]*~~~.*?(?:^[ \t>]*~~~|\z)|(?-s:``.+?``|`[^`\n]+`|\]\([^)\n]*\)|\[\[[^\]\n]*\]\]|https?://\S+)",
    )
    .ok()
});

fn between_words(text: &str, from: usize, start: usize, end: usize) -> bool {
    const QUOTES: [char; 5] = ['"', '\'', '`', '(', ')'];
    let before = text.get(from..start).unwrap_or("");
    let before = before.rsplit(['\n', '|']).next().unwrap_or("");
    let after = text.get(end..).unwrap_or("");
    let after = after.split(['\n', '|']).next().unwrap_or("");
    let quoted = before.ends_with(QUOTES) && after.starts_with(QUOTES);
    !quoted && before.contains(char::is_alphanumeric) && after.contains(char::is_alphanumeric)
}

pub(crate) fn no_em_dash(ctx: &FileCtx<'_>, out: &mut Vec<Finding>) {
    let bytes = ctx.text.as_bytes();
    let mut found = memchr::memmem::find_iter(bytes, EM_DASH.as_bytes()).peekable();
    if found.peek().is_none() {
        return;
    }
    let places = Places::new(ctx);
    let mut kept = KEPT_IN_PROSE
        .iter()
        .filter(|_| places.outside == Place::Prose)
        .flat_map(|re| re.find_iter(ctx.text))
        .peekable();
    for at in found {
        let end = at + EM_DASH.len();
        while kept.next_if(|span| span.end() <= at).is_some() {}
        let fixable = match places.at(at) {
            Place::Comment => {
                let from = places
                    .lexed
                    .comment_at(at)
                    .map_or(0, |comment| comment.start);
                between_words(ctx.text, from, at, end)
            }
            Place::Prose => {
                kept.peek().is_none_or(|span| at < span.start())
                    && between_words(ctx.text, 0, at, end)
            }
            Place::Code | Place::Value => false,
        };
        let finding = Finding::new(
            at,
            end,
            "em-dash found; use a comma, colon or separate sentence",
        );
        if !fixable {
            out.push(finding);
            continue;
        }
        let spaces = |side: &[u8]| side.iter().take_while(|byte| **byte == b' ').count();
        let before = bytes.get(..at).unwrap_or(&[]);
        let start = before
            .iter()
            .rposition(|byte| *byte != b' ')
            .map_or(0, |last| last + 1);
        out.push(finding.with_span_fix(start, end + spaces(bytes.get(end..).unwrap_or(&[])), ", "));
    }
}

trait SpanFix {
    fn with_span_fix(self, start: usize, end: usize, replacement: &str) -> Self;
}

impl SpanFix for Finding {
    fn with_span_fix(mut self, start: usize, end: usize, replacement: &str) -> Self {
        self.fix = Some(crate::diagnostic::Fix {
            start,
            end,
            replacement: replacement.to_owned(),
        });
        self
    }
}

static SECRET_PATTERNS: LazyLock<Vec<(&'static str, Regex)>> = LazyLock::new(|| {
    [
        ("AWS access key", r"\b(?:AKIA|ASIA)[0-9A-Z]{16}\b"),
        (
            "GitHub token",
            r"\b(?:ghp|gho|ghu|ghs|ghr)_[A-Za-z0-9]{36}\b|\bgithub_pat_[A-Za-z0-9_]{60,}",
        ),
        ("GitLab token", r"\bglpat-[A-Za-z0-9_-]{20}\b"),
        ("Slack token", r"\bxox[abposr]-[A-Za-z0-9-]{10,}"),
        ("Stripe live key", r"\b(?:sk|rk)_live_[A-Za-z0-9]{20,}"),
        (
            "Anthropic key",
            r"\bsk-ant-(?:api|admin)\d{2}-[A-Za-z0-9_-]{40,}",
        ),
        (
            "OpenAI key",
            r"\bsk-(?:proj|svcacct|admin)-[A-Za-z0-9_-]{40,}",
        ),
        ("Google API key", r"\bAIza[0-9A-Za-z_-]{35}\b"),
        ("npm token", r"\bnpm_[A-Za-z0-9]{36}\b"),
    ]
    .into_iter()
    .filter_map(|(name, pattern)| Regex::new(pattern).ok().map(|re| (name, re)))
    .collect()
});

const SECRET_LITERALS: &[&str] = &[
    "AKIA",
    "ASIA",
    "ghp_",
    "gho_",
    "ghu_",
    "ghs_",
    "ghr_",
    "github_pat_",
    "glpat-",
    "xox",
    "_live_",
    "sk-ant-",
    "sk-proj-",
    "sk-svcacct-",
    "sk-admin-",
    "AIza",
    "npm_",
    "PRIVATE KEY",
];

static SECRET_HINT: LazyLock<Option<AhoCorasick>> = LazyLock::new(|| {
    AhoCorasick::builder()
        .match_kind(MatchKind::LeftmostFirst)
        .build(SECRET_LITERALS)
        .ok()
});

fn may_hold_a_secret(text: &str) -> bool {
    SECRET_HINT.as_ref().is_none_or(|hint| hint.is_match(text))
}

static KEY_HEADER: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new("-----BEGIN (?:RSA |EC |DSA |OPENSSH |PGP |ENCRYPTED )?PRIVATE KEY(?: BLOCK)?-----")
        .ok()
});
static KEY_BODY: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new("^(?s:.{0,300}?)[A-Za-z0-9+/]{40}").ok());

struct PrivateKey {
    header: std::ops::Range<usize>,
    end: usize,
}

fn private_keys(text: &str) -> impl Iterator<Item = PrivateKey> {
    KEY_HEADER
        .iter()
        .flat_map(|re| re.find_iter(text))
        .filter_map(|header| {
            let after = text.get(header.end()..)?;
            let body = after.split("-----").next().unwrap_or(after);
            KEY_BODY.as_ref()?.is_match(body).then(|| PrivateKey {
                header: header.range(),
                end: header.end() + body.len(),
            })
        })
}

pub(crate) fn secrets(ctx: &FileCtx<'_>, out: &mut Vec<Finding>) {
    if !may_hold_a_secret(ctx.text) {
        return;
    }
    for (name, re) in SECRET_PATTERNS.iter() {
        for found in re.find_iter(ctx.text) {
            out.push(Finding::new(
                found.start(),
                found.end(),
                format!("possible {name} committed"),
            ));
        }
    }
    out.extend(private_keys(ctx.text).map(|key| {
        Finding::new(
            key.header.start,
            key.header.end,
            "possible private key committed",
        )
    }));
}

const SECRET_SHOWN_CHARS: usize = 4;

pub(crate) fn mask_secrets(line: &str) -> std::borrow::Cow<'_, str> {
    if !may_hold_a_secret(line) {
        return std::borrow::Cow::Borrowed(line);
    }
    let spans: Vec<(usize, usize)> = SECRET_PATTERNS
        .iter()
        .flat_map(|(_, re)| re.find_iter(line).map(|m| (m.start(), m.end())))
        .chain(private_keys(line).map(|key| (key.header.start, key.end)))
        .collect();
    if spans.is_empty() {
        return std::borrow::Cow::Borrowed(line);
    }
    let hidden = |at: usize| {
        spans.iter().any(|&(start, end)| {
            (start..end).contains(&at)
                && line
                    .get(start..at)
                    .is_some_and(|shown| shown.chars().count() >= SECRET_SHOWN_CHARS)
        })
    };
    std::borrow::Cow::Owned(
        line.char_indices()
            .map(|(at, c)| if hidden(at) { '*' } else { c })
            .collect(),
    )
}

fn holds(text: &str, literals: &[&str]) -> bool {
    literals
        .iter()
        .any(|literal| memchr::memmem::find(text.as_bytes(), literal.as_bytes()).is_some())
}

pub(crate) fn conflict_markers(ctx: &FileCtx<'_>, out: &mut Vec<Finding>) {
    if !holds(ctx.text, &["<<<<<<<", ">>>>>>>", "|||||||"]) {
        return;
    }
    let mut offset = 0;
    for line in ctx.text.split_inclusive('\n') {
        let trimmed = line.trim_end_matches(['\n', '\r']);
        let marker = (trimmed.starts_with("<<<<<<< ") || trimmed == "<<<<<<<")
            || trimmed.starts_with(">>>>>>> ")
            || trimmed.starts_with("||||||| ");
        if marker {
            out.push(Finding::new(
                offset,
                offset + trimmed.len(),
                "merge conflict marker",
            ));
        }
        offset += line.len();
    }
}

const fn is_invisible(c: char) -> bool {
    matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{200B}'..='\u{200D}' | '\u{2060}' | '\u{FEFF}' | '\u{00AD}')
}

const fn is_joined_script(c: char) -> bool {
    matches!(
        c,
        '\u{0600}'..='\u{109F}'
            | '\u{1780}'..='\u{18AF}'
            | '\u{1900}'..='\u{1C7F}'
            | '\u{1CD0}'..='\u{1CFF}'
            | '\u{A800}'..='\u{AAFF}'
            | '\u{ABC0}'..='\u{ABFF}'
            | '\u{FB50}'..='\u{FDFF}'
            | '\u{FE70}'..='\u{FEFC}'
            | '\u{10A00}'..='\u{11FFF}'
            | '\u{1E900}'..='\u{1E95F}'
    )
}

const fn is_unspaced_script(c: char) -> bool {
    matches!(
        c,
        '\u{0E00}'..='\u{0EFF}'
            | '\u{1000}'..='\u{109F}'
            | '\u{1780}'..='\u{17FF}'
            | '\u{1950}'..='\u{19DF}'
            | '\u{1A20}'..='\u{1AAF}'
            | '\u{A9E0}'..='\u{A9FF}'
            | '\u{AA60}'..='\u{AADF}'
    )
}

const fn is_pictograph(c: char) -> bool {
    matches!(
        c,
        '\u{00A9}' | '\u{00AE}' | '\u{3030}' | '\u{303D}' | '\u{3297}' | '\u{3299}'
            | '\u{2190}'..='\u{2BFF}'
            | '\u{1F000}'..='\u{1FAFF}'
    )
}

const fn ends_pictograph(c: char) -> bool {
    is_pictograph(c) || matches!(c, '\u{FE0F}' | '\u{E0020}'..='\u{E007F}')
}

fn shapes_text(c: char, before: Option<char>, after: Option<char>) -> bool {
    let beside =
        |in_script: fn(char) -> bool| before.is_some_and(in_script) || after.is_some_and(in_script);
    match c {
        '\u{200B}' => beside(is_unspaced_script),
        '\u{200C}' => beside(is_joined_script),
        '\u{200D}' => {
            beside(is_joined_script)
                || (before.is_some_and(ends_pictograph) && after.is_some_and(is_pictograph))
        }
        _ => false,
    }
}

pub(crate) fn invisible_unicode(ctx: &FileCtx<'_>, out: &mut Vec<Finding>) {
    if ctx.text.is_ascii() {
        return;
    }
    let places = LazyCell::new(|| Places::new(ctx));
    let mut chars = ctx.text.char_indices().peekable();
    let mut last = None;
    while let Some((at, c)) = chars.next() {
        let before = last.replace(c);
        if !is_invisible(c) || (at == 0 && c == '\u{FEFF}') {
            continue;
        }
        if shapes_text(c, before, chars.peek().map(|&(_, after)| after)) {
            continue;
        }
        let finding = Finding::new(
            at,
            at + c.len_utf8(),
            format!("invisible character U+{:04X}", u32::from(c)),
        );
        out.push(if places.at(at) == Place::Value {
            finding
        } else {
            finding.with_fix("")
        });
    }
}

pub(crate) fn no_smart_quotes(ctx: &FileCtx<'_>, out: &mut Vec<Finding>) {
    if ctx.text.is_ascii() || !ctx.lang.is_code() {
        return;
    }
    let places = LazyCell::new(|| Places::new(ctx));
    for (at, c) in ctx.text.char_indices() {
        let replacement = match c {
            '\u{2018}' | '\u{2019}' => "'",
            '\u{201C}' | '\u{201D}' => "\"",
            _ => continue,
        };
        let finding = Finding::new(at, at + c.len_utf8(), "curly quote in code");
        out.push(if places.at(at) == Place::Value {
            finding
        } else {
            finding.with_fix(replacement)
        });
    }
}

static DEBUG_JS: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r"\bconsole\.(?:log|debug|trace|dir)\s*\(|^\s*debugger\s*;?\s*$").ok()
});
static DEBUG_PY: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"\bbreakpoint\(\)|\bpdb\.set_trace\(\)|^\s*import i?pdb\b").ok());
static DEBUG_RS: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"\bdbg!\s*\(").ok());
static DEBUG_RB: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"\bbinding\.(?:pry|irb)\b|\bbyebug\b").ok());

pub(crate) fn debug_leftovers(ctx: &FileCtx<'_>, options: &Options, out: &mut Vec<Finding>) {
    if options
        .debug_allow_paths
        .iter()
        .any(|prefix| ctx.path.starts_with(prefix.as_str()))
    {
        return;
    }
    let (literals, re): (&[&str], _) = match ctx.lang {
        lang if lang.is_js_family() => (&["console.", "debugger"], &DEBUG_JS),
        Lang::Python => (&["breakpoint()", "pdb"], &DEBUG_PY),
        Lang::Rust => (&["dbg!"], &DEBUG_RS),
        Lang::Ruby => (&["binding.", "byebug"], &DEBUG_RB),
        _ => return,
    };
    if !holds(ctx.text, literals) {
        return;
    }
    let Some(re) = re.as_ref() else { return };
    let lexed = LazyCell::new(|| comments::lex(ctx.text, ctx.lang));
    let mut offset = 0;
    for line in ctx.text.split_inclusive('\n') {
        for found in re.find_iter(line) {
            let start = offset + found.start();
            let at = start + found.as_str().len() - found.as_str().trim_start().len();
            if lexed.in_string(at) {
                continue;
            }
            out.push(Finding::new(
                start,
                start + found.as_str().trim_end().len(),
                format!("debug leftover `{}`", found.as_str().trim()),
            ));
        }
        offset += line.len();
    }
}

fn has_extension(ctx: &FileCtx<'_>, extensions: &[&str]) -> bool {
    std::path::Path::new(ctx.path)
        .extension()
        .is_some_and(|ext| {
            extensions
                .iter()
                .any(|known| ext.eq_ignore_ascii_case(known))
        })
}

const PATCHES: &[&str] = &["patch", "diff"];
const TABLES: &[&str] = &["csv", "tsv", "tab"];

pub(crate) fn trailing_whitespace(ctx: &FileCtx<'_>, out: &mut Vec<Finding>) {
    if ctx.lang == Lang::Markdown || has_extension(ctx, PATCHES) || has_extension(ctx, TABLES) {
        return;
    }
    let bytes = ctx.text.as_bytes();
    let mut start = 0;
    for end in memchr::memchr_iter(b'\n', bytes).chain([bytes.len()]) {
        let line = ctx.text.get(start..end).unwrap_or("");
        if matches!(line.as_bytes().last(), Some(b' ' | b'\t' | b'\r')) {
            let content = line.trim_end_matches('\r');
            let kept = content.trim_end_matches([' ', '\t']);
            if kept.len() < content.len() {
                out.push(
                    Finding::new(
                        start + kept.len(),
                        start + content.len(),
                        "trailing whitespace",
                    )
                    .with_fix(""),
                );
            }
        }
        start = end + 1;
    }
}

static YAML_BLOCK_HEADER: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"(?:^|\s)[|>][1-9]?([+-]?)[1-9]?(?:\s+#.*)?\s*$").ok());

fn chomping_of_last_yaml_block<'a>(ctx: &FileCtx<'a>) -> Option<&'a str> {
    if ctx.lang != Lang::Yaml {
        return None;
    }
    let header = YAML_BLOCK_HEADER.as_ref()?;
    let mut outermost = None;
    let mut inner = usize::MAX;
    for line in ctx.text.lines().rev() {
        let indent = line.len() - line.trim_start_matches(' ').len();
        if indent >= inner || line.trim().is_empty() {
            continue;
        }
        if inner != usize::MAX
            && let Some(found) = header.captures(line)
        {
            outermost = found.get(1).map(|chomping| chomping.as_str());
        }
        inner = indent;
        if indent == 0 {
            break;
        }
    }
    outermost
}

pub(crate) fn final_newline(ctx: &FileCtx<'_>, out: &mut Vec<Finding>) {
    let text = ctx.text;
    if text.is_empty() {
        return;
    }
    if !text.ends_with('\n') {
        let finding = Finding::new(text.len(), text.len(), "missing final newline");
        let is_value = chomping_of_last_yaml_block(ctx).is_some_and(|chomping| chomping != "-");
        out.push(if is_value {
            finding
        } else {
            finding.with_fix("\n")
        });
        return;
    }
    if has_extension(ctx, PATCHES) {
        return;
    }
    let trimmed = text.trim_end_matches(['\n', '\r']);
    let newline = if text.ends_with("\r\n") { "\r\n" } else { "\n" };
    if text.len() - trimmed.len() > newline.len() && !trimmed.is_empty() {
        let finding = Finding::new(
            trimmed.len(),
            text.len(),
            "extra blank lines at end of file",
        );
        out.push(if chomping_of_last_yaml_block(ctx) == Some("+") {
            finding
        } else {
            finding.with_fix(newline)
        });
    }
}

pub(crate) fn no_crlf(ctx: &FileCtx<'_>, out: &mut Vec<Finding>) {
    if has_extension(ctx, PATCHES) {
        return;
    }
    for at in memchr::memmem::find_iter(ctx.text.as_bytes(), b"\r\n") {
        out.push(Finding::new(at, at + 2, "CRLF line ending").with_fix("\n"));
    }
}

pub(crate) fn max_lines(
    ctx: &FileCtx<'_>,
    options: &Options,
    lines: usize,
    out: &mut Vec<Finding>,
) {
    let count = if ctx.text.ends_with('\n') {
        lines.saturating_sub(1)
    } else {
        lines
    };
    if count > options.max_lines {
        out.push(Finding::new(
            0,
            0,
            format!("{count} lines, budget is {}", options.max_lines),
        ));
    }
}

static TODO: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"\b(?:TODO|FIXME|XXX|HACK)\b").ok());

pub(crate) fn todo_comments(ctx: &FileCtx<'_>, out: &mut Vec<Finding>) {
    let Some(re) = TODO.as_ref() else { return };
    for comment in comments::find(ctx.text, ctx.lang) {
        if let Some(found) = re.find(&comment.body) {
            out.push(Finding::new(
                comment.start,
                comment.end,
                format!("{} marker", found.as_str()),
            ));
        }
    }
}

pub(crate) fn json_syntax(ctx: &FileCtx<'_>, out: &mut Vec<Finding>) {
    if std::path::Path::new(ctx.path)
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("jsonl"))
    {
        return;
    }
    if let Err(error) = serde_json::from_str::<serde::de::IgnoredAny>(ctx.text) {
        let offset = offset_of(ctx.text, error.line(), error.column());
        out.push(Finding::new(
            offset,
            offset,
            format!("invalid JSON: {error}"),
        ));
    }
}

pub(crate) fn toml_syntax(ctx: &FileCtx<'_>, out: &mut Vec<Finding>) {
    if let Err(error) = toml::from_str::<toml::Table>(ctx.text) {
        let offset = error.span().map_or(0, |span| span.start);
        let message = error.message().to_owned();
        out.push(Finding::new(
            offset,
            offset,
            format!("invalid TOML: {message}"),
        ));
    }
}

fn offset_of(text: &str, line: usize, column: usize) -> usize {
    let mut offset = 0;
    for (index, content) in text.split_inclusive('\n').enumerate() {
        if index + 1 == line {
            return offset + column.saturating_sub(1).min(content.len());
        }
        offset += content.len();
    }
    text.len()
}

#[cfg(test)]
mod tests {
    use super::{
        FileCtx, Options, conflict_markers, debug_leftovers, final_newline, invisible_unicode,
        no_comments, no_em_dash, secrets, trailing_whitespace,
    };
    use crate::config::Config;
    use crate::diagnostic::Finding;
    use crate::lang::Lang;

    fn run(
        path: &str,
        text: &str,
        check: impl Fn(&FileCtx<'_>, &mut Vec<Finding>),
    ) -> Vec<Finding> {
        let ctx = FileCtx {
            path,
            text,
            lang: Lang::detect(path),
        };
        let mut out = Vec::new();
        check(&ctx, &mut out);
        out
    }

    #[test]
    fn em_dash_is_found_and_fixed() {
        let found = run("a.md", "one \u{2014} two", no_em_dash);
        assert_eq!(found.len(), 1, "count");
        let fix = found.first().and_then(|f| f.fix.clone()).unwrap();
        assert_eq!(
            (fix.start, fix.end, fix.replacement.as_str()),
            (3, 8, ", "),
            "fix span"
        );
    }

    #[test]
    fn comments_respect_directives() {
        let options = Options::from_config(&Config::default());
        let src =
            "// eslint-disable-next-line\n/*! MIT */\n// @ts-expect-error\nlet a = 1; // nope\n";
        let found = run("a.ts", src, |ctx, out| no_comments(ctx, &options, out));
        assert_eq!(found.len(), 1, "only the plain comment");
        let py = run("a.py", "import x  # noqa: F401\n# real\n", |ctx, out| {
            no_comments(ctx, &options, out);
        });
        assert_eq!(py.len(), 1, "python");
    }

    #[test]
    fn finds_secrets_markers_and_unicode() {
        assert_eq!(
            run(
                "a.env",
                &format!("AWS={}{}\n", "AKIA", "ABCDEFGHIJKLMNOP"),
                secrets
            )
            .len(),
            1,
            "aws"
        );
        assert_eq!(
            run(
                "a.ts",
                "<<<<<<< HEAD\na\n=======\nb\n>>>>>>> x\n",
                conflict_markers
            )
            .len(),
            2,
            "markers"
        );
        assert_eq!(
            run("a.ts", "let a\u{202E} = 1;\n", invisible_unicode).len(),
            1,
            "bidi"
        );
    }

    #[test]
    fn whitespace_and_debug() {
        assert_eq!(
            run("a.ts", "a  \nb\n", trailing_whitespace).len(),
            1,
            "trailing"
        );
        assert_eq!(run("a.ts", "a", final_newline).len(), 1, "newline");
        assert_eq!(run("a.ts", "a\n\n\n", final_newline).len(), 1, "extra");
        let options = Options::from_config(&Config::default());
        assert_eq!(
            run("a.ts", "console.log(1)\n", |c, o| debug_leftovers(
                c, &options, o
            ))
            .len(),
            1,
            "console"
        );
        assert_eq!(
            run("a.rs", &format!("let x = {}(1);\n", "dbg!"), |c, o| {
                debug_leftovers(c, &options, o);
            })
            .len(),
            1,
            "dbg"
        );
    }

    #[test]
    fn every_kind_of_secret_marker_and_debug_call_is_found() {
        let long = "a1B2".repeat(20);
        let upper = "ABCD".repeat(4);
        let exact = |length: usize| long.get(..length).unwrap().to_owned();
        let samples = [
            ["AKIA", &upper].concat(),
            ["ASIA", &upper].concat(),
            ["ghp_", &exact(36)].concat(),
            ["gho_", &exact(36)].concat(),
            ["ghu_", &exact(36)].concat(),
            ["ghs_", &exact(36)].concat(),
            ["ghr_", &exact(36)].concat(),
            ["github_pat_", &long].concat(),
            ["glpat-", &exact(20)].concat(),
            ["xoxb-", &exact(12)].concat(),
            ["sk_live_", &exact(24)].concat(),
            ["rk_live_", &exact(24)].concat(),
            ["sk-ant-api03-", &exact(44)].concat(),
            ["sk-ant-admin01-", &exact(44)].concat(),
            ["sk-proj-", &exact(44)].concat(),
            ["sk-svcacct-", &exact(44)].concat(),
            ["sk-admin-", &exact(44)].concat(),
            ["AIza", &exact(35)].concat(),
            ["npm_", &exact(36)].concat(),
            ["-----BEGIN ", "PRIVATE KEY-----", &long].concat(),
            ["-----BEGIN RSA ", "PRIVATE KEY-----", &long].concat(),
            ["-----BEGIN PGP ", "PRIVATE KEY BLOCK-----", &long].concat(),
        ];
        for sample in &samples {
            let line = format!("key = {sample} end");
            assert_eq!(run("a.txt", &line, secrets).len(), 1, "{sample}");
            assert_ne!(super::mask_secrets(&line), line, "{sample}");
        }
        for (_, pattern) in super::SECRET_PATTERNS.iter() {
            assert!(
                samples.iter().any(|sample| pattern.is_match(sample)),
                "{pattern} has no sample"
            );
        }
        for marker in ["<<<<<<<", "<<<<<<< a", ">>>>>>> b", "||||||| c"] {
            let text = format!("x\r\n{marker}\r\ny");
            assert_eq!(run("a.txt", &text, conflict_markers).len(), 1, "{marker}");
        }
        for (path, call) in [
            ("a.js", "console.log(1)"),
            ("a.js", "console.debug (1)"),
            ("a.tsx", "console.trace(1)"),
            ("a.ts", "console.dir(1)"),
            ("a.js", "  debugger;"),
            ("a.py", "breakpoint()"),
            ("a.py", "pdb.set_trace()"),
            ("a.py", "import pdb"),
            ("a.py", "import ipdb"),
            ("a.rs", "dbg!(1)"),
            ("a.rb", "binding.pry"),
            ("a.rb", "binding.irb"),
            ("a.rb", "byebug"),
        ] {
            assert_eq!(debug_columns(path, call).len(), 1, "{call}");
        }
    }

    #[test]
    fn trailing_whitespace_is_found_on_every_kind_of_line() {
        let parts = ["a", " ", "\t", "\r", "\n", "\r\n", "\u{e4}", "\u{a0}"];
        for number in 0..8_usize.pow(5) {
            let text: String = (0..5)
                .map(|at| parts[number.wrapping_shr(3 * at) & 7])
                .collect();
            let mut wanted = Vec::new();
            let mut offset = 0;
            for line in text.split_inclusive('\n') {
                let content = line.trim_end_matches(['\n', '\r']);
                let kept = content.trim_end_matches([' ', '\t']);
                if kept.len() < content.len() {
                    wanted.push((offset + kept.len(), offset + content.len()));
                }
                offset += line.len();
            }
            let found: Vec<(usize, usize)> = run("a.txt", &text, trailing_whitespace)
                .iter()
                .map(|found| (found.start, found.end))
                .collect();
            assert_eq!(found, wanted, "{text:?}");
        }
    }

    fn debug_columns(path: &str, text: &str) -> Vec<usize> {
        let options = Options::from_config(&Config::default());
        run(path, text, |c, o| debug_leftovers(c, &options, o))
            .into_iter()
            .map(|finding| finding.start)
            .collect()
    }

    #[test]
    fn debug_text_inside_strings_is_not_a_leftover() {
        let own_line = "const s = `\nconsole.log(1)\n`;\nconst q = '\\\nconsole.log(2)';\n";
        assert!(debug_columns("a.js", own_line).is_empty(), "own line");
        let inline = "const t = \"console.log(1)\";\nconst u = `x console.log(2)`;\n";
        assert!(debug_columns("a.ts", inline).is_empty(), "inline");
        let debugger = "const v = `\ndebugger;\n`;\n";
        assert!(debug_columns("a.js", debugger).is_empty(), "debugger");
    }

    #[test]
    fn debug_calls_next_to_strings_are_found() {
        let beside = "foo(\"console.log(\", console.log(3));\n";
        assert_eq!(debug_columns("a.js", beside), vec![20], "beside");
        let interpolated = "const w = `a ${console.log(4)} console.log(5)`;\n";
        assert_eq!(
            debug_columns("a.ts", interpolated),
            vec![15],
            "interpolated"
        );
        let vue = "<script setup>\nconst x = 'console.log(1)'; console.log(x)\n</script>\n";
        assert_eq!(debug_columns("a.vue", vue), vec![43], "vue");
        let regex = "s.replace(/(\"v\"\\s*)\"[^\"]*\"/, `$1\"x\"`);\nconsole.log(s);\n";
        assert_eq!(debug_columns("a.mjs", regex), vec![39], "after a regex");
        let rust = format!("let s = \"{0}(x)\"; {0}(s);\n", "dbg!");
        assert_eq!(debug_columns("a.rs", &rust), vec![19], "rust");
    }
}
