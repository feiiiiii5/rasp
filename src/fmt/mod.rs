#[cfg(feature = "js")]
mod astro;
#[cfg(feature = "js")]
mod biome;
pub(crate) mod depth;
pub(crate) mod discover;
mod editorconfig;
#[cfg(feature = "js")]
mod erb;
mod external_cache;
#[cfg(feature = "js")]
mod liquid_code;
#[cfg(feature = "markup")]
mod markup;
mod node_config;
pub(crate) mod options;
#[cfg(feature = "js")]
mod oxc;
#[cfg(feature = "python")]
mod python;
#[cfg(feature = "js")]
mod server_tags;
mod sort_order;
mod stable;
#[cfg(feature = "js")]
mod static_config;
#[cfg(feature = "js")]
mod template;
#[cfg(feature = "js")]
mod yaml_quotes;

use std::cell::Cell;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, bail};
#[cfg(feature = "js")]
use oxc_formatter_htmlish::HtmlishVariant;
use rayon::prelude::*;

use self::discover::ConfigError;
pub(crate) use self::discover::{Discovery, Group, Resolver, is_formatter_config};
pub(crate) use self::options::{EndOfLine, FmtOptions, Options, Parser};
#[cfg(feature = "js")]
use self::oxc::verbatim_lines;
pub(crate) use self::stable::Left;
use self::stable::{Passes, Settled};
use crate::engine::{self, Request};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    #[cfg(feature = "python")]
    Python,
    #[cfg(feature = "js")]
    Oxc(oxc::Language),
    #[cfg(feature = "markup")]
    Svelte,
    External(crate::tools::Formatter),
}

pub(crate) fn extension(rel: &str) -> String {
    let name = rel.rsplit('/').next().unwrap_or(rel);
    name.rsplit_once('.')
        .map_or_default(|(_, ext)| ext.to_ascii_lowercase())
}

const EXCLUDED_NAMES: &[&str] = &[
    "package-lock.json",
    "pnpm-lock.yaml",
    "yarn.lock",
    "bun.lock",
    "deno.lock",
    "composer.lock",
    "Pipfile.lock",
    "flake.lock",
    "Cargo.lock",
    "poetry.lock",
    "uv.lock",
    "pdm.lock",
];

impl Kind {
    pub(crate) fn detect(rel: &str) -> Option<Self> {
        let name = rel.rsplit('/').next().unwrap_or(rel);
        if EXCLUDED_NAMES.contains(&name) {
            return None;
        }
        if let Some(formatter) = crate::tools::formatter(name) {
            return Some(Self::External(formatter));
        }
        let ext = extension(name);
        #[cfg(feature = "python")]
        if matches!(ext.as_str(), "py" | "pyi") {
            return Some(Self::Python);
        }
        #[cfg(feature = "markup")]
        if ext == "svelte" {
            return Some(Self::Svelte);
        }
        #[cfg(feature = "js")]
        if let Some(language) = web_language(name, &ext) {
            return Some(Self::Oxc(language));
        }
        None
    }

    fn with_parser(self, parser: Option<Parser>) -> Result<Self, Parser> {
        match (self, parser) {
            (kind, None) => Ok(kind),
            #[cfg(feature = "js")]
            (Self::Oxc(_), Some(parser)) => parsed_language(self, parser).map(Self::Oxc),
            (kind, Some(_)) => Ok(kind),
        }
    }

    const fn native(self) -> bool {
        match self {
            #[cfg(feature = "python")]
            Self::Python => false,
            _ => true,
        }
    }

    pub(crate) const fn group(self) -> Group {
        match self {
            #[cfg(feature = "python")]
            Self::Python => Group::Python,
            #[cfg(feature = "markup")]
            Self::Svelte => Group::Svelte,
            Self::External(_) => Group::External,
            #[cfg(feature = "js")]
            Self::Oxc(language) => match language {
                oxc::Language::Js(_) => Group::Script,
                oxc::Language::Json(_) => Group::Json,
                oxc::Language::Css(_) => Group::Css,
                oxc::Language::Yaml => Group::Yaml,
                oxc::Language::Markdown => Group::Markdown,
                oxc::Language::Toml => Group::Toml,
                oxc::Language::Graphql => Group::Graphql,
                oxc::Language::Html(_) => Group::Html,
            },
        }
    }
}

#[cfg(feature = "js")]
const fn parsed_language(kind: Kind, parser: Parser) -> Result<oxc::Language, Parser> {
    use oxc_formatter::SourceType;
    use oxc_formatter_css::CssVariant;
    use oxc_formatter_htmlish::HtmlishVariant;
    use oxc_formatter_json::JsonVariant;

    use self::oxc::Language;

    let current = match kind {
        Kind::Oxc(language) => Some(language),
        _ => None,
    };
    Ok(match (parser, current) {
        (Parser::Babel | Parser::Typescript, Some(language @ Language::Js(_)))
        | (
            Parser::Html,
            Some(language @ Language::Html(HtmlishVariant::Html | HtmlishVariant::Xhtml)),
        ) => language,
        (Parser::Babel, _) => Language::Js(SourceType::jsx()),
        (Parser::Typescript, _) => Language::Js(SourceType::ts()),
        (Parser::Json, _) => Language::Json(JsonVariant::Json),
        (Parser::Json5, _) => Language::Json(JsonVariant::Json5),
        (Parser::Jsonc, _) => Language::Json(JsonVariant::Jsonc),
        (Parser::JsonStringify, _) => Language::Json(JsonVariant::JsonStringify),
        (Parser::Css, _) => Language::Css(CssVariant::Css),
        (Parser::Scss, _) => Language::Css(CssVariant::Scss),
        (Parser::Less, _) => Language::Css(CssVariant::Less),
        (Parser::Markdown | Parser::Mdx, _) => Language::Markdown,
        (Parser::Yaml, _) => Language::Yaml,
        (Parser::Graphql, _) => Language::Graphql,
        (Parser::Html, _) => Language::Html(HtmlishVariant::Html),
        (Parser::Vue, _) => Language::Html(HtmlishVariant::Vue),
        (Parser::Angular, _) => Language::Html(HtmlishVariant::Angular),
        (Parser::Astro, _) => Language::Html(HtmlishVariant::Astro),
        (Parser::Lwc | Parser::Glimmer | Parser::Svelte, _) => return Err(parser),
    })
}

#[cfg(feature = "js")]
fn web_language(name: &str, ext: &str) -> Option<oxc::Language> {
    use oxc_formatter::SourceType;
    use oxc_formatter_css::CssVariant;
    use oxc_formatter_htmlish::HtmlishVariant;
    use oxc_formatter_json::JsonVariant;

    use self::oxc::Language;

    Some(match ext {
        "js" | "jsx" | "mjs" | "cjs" | "ts" | "tsx" | "mts" | "cts" => {
            Language::Js(SourceType::from_path(name).ok()?)
        }
        "es" | "es6" | "jsm" | "wxs" => Language::Js(SourceType::from_extension("js").ok()?),
        "toml" => Language::Toml,
        "graphql" | "gql" | "graphqls" => Language::Graphql,
        _ if name == "Pipfile" => Language::Toml,
        _ if matches!(name, "package.json" | "composer.json") => {
            Language::Json(JsonVariant::JsonStringify)
        }
        "json" | "4dform" | "4dproject" | "avsc" | "geojson" | "gltf" | "har"
        | "json-tmlanguage" | "mcmeta" | "tfstate" | "topojson" | "webapp" | "webmanifest"
        | "yyp" => Language::Json(JsonVariant::Json),
        "importmap" => Language::Json(JsonVariant::JsonStringify),
        _ if matches!(
            name,
            ".all-contributorsrc"
                | ".arcconfig"
                | ".c8rc"
                | ".htmlhintrc"
                | ".imgbotconfig"
                | ".nycrc"
                | ".tern-config"
                | ".tern-project"
                | ".watchmanconfig"
                | ".babelrc"
                | ".jscsrc"
                | ".jshintrc"
                | ".jslintrc"
                | ".swcrc"
        ) =>
        {
            Language::Json(JsonVariant::Json)
        }
        "jsonc" | "code-snippets" | "code-workspace" | "sublime-settings" | "sublime-project" => {
            Language::Json(JsonVariant::Jsonc)
        }
        "json5" => Language::Json(JsonVariant::Json5),
        "css" | "wxss" | "pcss" | "postcss" => Language::Css(CssVariant::Css),
        "scss" => Language::Css(CssVariant::Scss),
        "less" => Language::Css(CssVariant::Less),
        "yml" | "yaml" | "mir" | "reek" | "rviz" | "sublime-syntax" => Language::Yaml,
        _ if matches!(
            name,
            ".clang-format"
                | ".clang-tidy"
                | ".clangd"
                | ".gemrc"
                | ".releaserc"
                | "CITATION.cff"
                | "glide.lock"
                | ".prettierrc"
                | ".stylelintrc"
                | ".lintstagedrc"
        ) =>
        {
            Language::Yaml
        }
        "md" | "markdown" | "livemd" | "mdown" | "mdwn" | "mkd" | "mkdn" | "mkdown" | "ronn"
        | "workbook" => Language::Markdown,
        "html" if name.ends_with(".component.html") => Language::Html(HtmlishVariant::Angular),
        "html" | "htm" | "hta" => Language::Html(HtmlishVariant::Html),
        "xhtml" | "xht" => Language::Html(HtmlishVariant::Xhtml),
        "vue" => Language::Html(HtmlishVariant::Vue),
        "astro" => Language::Html(HtmlishVariant::Astro),
        _ => return None,
    })
}

const STACK_SIZE: usize = 64 << 20;
const MAX_THREADS: usize = 64;

fn worker_threads() -> usize {
    std::env::var("RAYON_NUM_THREADS")
        .ok()
        .and_then(|threads| threads.parse::<usize>().ok())
        .filter(|&threads| threads > 0)
        .unwrap_or_else(|| {
            std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get)
        })
        .min(MAX_THREADS)
}

static WORKERS: LazyLock<Result<rayon::ThreadPool, String>> = LazyLock::new(|| {
    rayon::ThreadPoolBuilder::new()
        .num_threads(worker_threads())
        .stack_size(STACK_SIZE)
        .build()
        .map_err(|error| error.to_string())
});

pub(crate) fn on_large_stacks<T: Send>(work: impl FnOnce() -> T + Send) -> Result<T> {
    match &*WORKERS {
        Ok(pool) => Ok(pool.install(work)),
        Err(error) => bail!(
            "cannot start formatter threads with {} MiB stacks: {error}",
            STACK_SIZE >> 20
        ),
    }
}

pub(crate) fn on_large_stack<T: Send>(work: impl FnOnce() -> T + Send) -> Result<T> {
    std::thread::scope(|scope| {
        let thread = std::thread::Builder::new()
            .stack_size(STACK_SIZE)
            .spawn_scoped(scope, work)
            .with_context(|| {
                format!(
                    "cannot start a formatter thread with a {} MiB stack",
                    STACK_SIZE >> 20
                )
            })?;
        Ok(thread
            .join()
            .unwrap_or_else(|panic| std::panic::resume_unwind(panic)))
    })
}

fn depth_syntax(kind: Kind, path: &Path) -> Option<depth::Syntax> {
    let ext = extension(&path.to_string_lossy());
    Some(match kind.group() {
        Group::Script => depth::Syntax::Script {
            jsx: !matches!(ext.as_str(), "ts" | "mts" | "cts"),
        },
        Group::Json => depth::Syntax::Script { jsx: false },
        Group::Css => depth::Syntax::Css,
        Group::Yaml => depth::Syntax::Yaml,
        Group::Toml => depth::Syntax::Toml,
        Group::Graphql => depth::Syntax::Graphql,
        Group::Markdown => depth::Syntax::Markdown,
        Group::Html if ext == "astro" => depth::Syntax::Astro,
        Group::Html => depth::Syntax::Markup {
            expressions: !matches!(ext.as_str(), "html" | "htm" | "hta" | "xhtml" | "xht"),
        },
        Group::Svelte => depth::Syntax::Markup { expressions: true },
        Group::Python => depth::Syntax::Python,
        Group::External => return None,
    })
}

const fn ignores_require_pragma(kind: Kind) -> bool {
    #[cfg(feature = "js")]
    {
        matches!(
            kind,
            Kind::Oxc(oxc::Language::Json(oxc_formatter_json::JsonVariant::Json))
        )
    }
    #[cfg(not(feature = "js"))]
    {
        let _ = kind;
        false
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Kept {
    #[default]
    Nothing,
    Page,
    Part,
}

impl Kept {
    fn note(self, path: &str) -> Option<String> {
        match self {
            Self::Nothing => None,
            Self::Page => Some(template_note(path)),
            Self::Part => Some(format!(
                "{path} holds code that does not parse, so that code stays as written"
            )),
        }
    }
}

#[cfg(test)]
pub(crate) fn format_text(
    path: &Path,
    kind: Kind,
    text: &str,
    options: &Options,
) -> Result<String> {
    format_or_leave(path, kind, text, options, &Cell::default())
}

fn format_or_leave(
    path: &Path,
    kind: Kind,
    text: &str,
    options: &Options,
    kept: &Cell<Kept>,
) -> Result<String> {
    #[cfg(not(any(feature = "js", feature = "markup")))]
    let _ = kept;
    if options.require_pragma == Some(true) && !ignores_require_pragma(kind) && !has_pragma(text) {
        return Ok(text.to_owned());
    }
    if is_xml(path, text) || is_machine_description(path, text) {
        return Ok(text.to_owned());
    }
    if depth_syntax(kind, path).is_some_and(|syntax| depth::is_too_deep(text, syntax)) {
        bail!(
            "nested more than {} levels deep, too deep to format",
            depth::MAX_NESTING
        );
    }
    match kind {
        #[cfg(feature = "python")]
        Kind::Python => python::format(path, text, options),
        #[cfg(feature = "js")]
        Kind::Oxc(language) => {
            let name = path.to_string_lossy();
            let group = kind.group();
            let leave = || {
                kept.set(Kept::Page);
                text.to_owned()
            };
            if matches!(group, Group::Html) && server_tags::has(text) {
                return Ok(leave());
            }
            if options.biome == Some(true) && biome::handles(group, &extension(&name)) {
                return biome::format(&name, group, options, text);
            }
            if matches!(language, oxc::Language::Yaml)
                && let Some(json) = json_in_yaml_config(path, options, text)
            {
                return Ok(json);
            }
            let format = |text: &str| oxc::format(options, language, text);
            match language {
                oxc::Language::Html(HtmlishVariant::Html | HtmlishVariant::Xhtml) => {
                    template::format_html(&name, text, format)
                        .map(|formatted| formatted.unwrap_or_else(leave))
                }
                oxc::Language::Markdown => liquid_code::format_markdown(text, format),
                oxc::Language::Yaml => erb::format_yaml(text, format),
                _ => format(text),
            }
        }
        Kind::External(_) => bail!("{} needs the project formatter settings", path.display()),
        #[cfg(feature = "markup")]
        Kind::Svelte => {
            let _ = path;
            markup::format_svelte(text, options, &|| kept.set(Kept::Part))
        }
    }
}

fn is_machine_description(path: &Path, text: &str) -> bool {
    path.extension().is_some_and(|ext| ext == "md")
        && [";", "/*", "(define_"]
            .iter()
            .any(|start| text.trim_start().starts_with(start))
        && text.lines().any(|line| line.starts_with("(define_"))
}

fn is_xml(path: &Path, text: &str) -> bool {
    let starts: &[&str] = match path.extension().and_then(|ext| ext.to_str()) {
        Some("ts") => &[
            "<?xml",
            "<!DOCTYPE TS",
            "<TS version=",
            "<TS language=",
            "<TS sourcelanguage=",
        ],
        Some("tsx") => &["<?xml"],
        _ => &[],
    };
    starts.iter().any(|start| text.starts_with(start))
}

#[cfg(feature = "js")]
fn json_in_yaml_config(path: &Path, options: &Options, text: &str) -> Option<String> {
    let name = path.file_name()?.to_str()?;
    if !matches!(name, ".prettierrc" | ".stylelintrc" | ".lintstagedrc") {
        return None;
    }
    oxc::format(
        options,
        oxc::Language::Json(oxc_formatter_json::JsonVariant::Json),
        text,
    )
    .ok()
}

fn has_pragma(text: &str) -> bool {
    let head = text.trim_start();
    let end = head
        .find("*/")
        .or_else(|| head.find("-->"))
        .unwrap_or_else(|| head.len().min(512));
    let block = head.get(..end).unwrap_or(head);
    let leading_comment = head.starts_with("/*")
        || head.starts_with("//")
        || head.starts_with('#')
        || head.starts_with("<!--");
    leading_comment && (block.contains("@format") || block.contains("@prettier"))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Span {
    Lines(usize, usize),
    Bytes(usize, usize),
}

impl Span {
    fn lines(self, text: &str) -> (usize, usize) {
        match self {
            Self::Lines(start, end) => (start.saturating_sub(1), end.saturating_sub(1)),
            Self::Bytes(start, end) => {
                let line = |at: usize| {
                    text.as_bytes()
                        .get(..at.min(text.len()))
                        .map_or(0, |head| memchr::memchr_iter(b'\n', head).count())
                };
                (line(start), line(end))
            }
        }
    }
}

pub(crate) fn splice_range(original: &str, formatted: &str, span: Span) -> String {
    let (start, end) = span.lines(original);
    let old: Vec<&str> = original.split_inclusive('\n').collect();
    let new: Vec<&str> = formatted.split_inclusive('\n').collect();
    let diff = similar::capture_diff_slices(similar::Algorithm::Myers, &old, &new);
    let mut out = String::with_capacity(original.len());
    for op in diff {
        let old_range = op.old_range();
        let new_range = op.new_range();
        if matches!(op.tag(), similar::DiffTag::Replace) && old_range.len() == new_range.len() {
            for (line, replacement) in old_range.zip(new_range) {
                let pick = if (start..=end).contains(&line) {
                    new.get(replacement)
                } else {
                    old.get(line)
                };
                out.extend(pick.copied());
            }
            continue;
        }
        let touches = if old_range.is_empty() {
            old_range.start >= start && old_range.start <= end + 1
        } else {
            old_range.start <= end && old_range.end > start
        };
        let lines = if matches!(op.tag(), similar::DiffTag::Equal) || !touches {
            old.get(old_range)
        } else {
            new.get(new_range)
        };
        out.extend(lines.unwrap_or_default().iter().copied());
    }
    out
}

#[derive(Debug)]
pub(crate) struct Changed {
    pub(crate) path: String,
    pub(crate) added: usize,
    pub(crate) removed: usize,
    pub(crate) diff: Option<String>,
}

#[derive(Debug)]
pub(crate) struct Failed {
    pub(crate) path: String,
    pub(crate) message: String,
    pub(crate) missing: Option<&'static str>,
}

impl Failed {
    fn external(path: &str, error: &anyhow::Error) -> Self {
        Self {
            path: path.to_owned(),
            message: format!("{error:#}"),
            missing: error
                .downcast_ref::<crate::tools::managed::NotInstalled>()
                .map(|missing| missing.tool),
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct Report {
    pub(crate) changed: Vec<Changed>,
    pub(crate) failed: Vec<Failed>,
    pub(crate) files: usize,
    pub(crate) duration: Duration,
    pub(crate) notes: Vec<String>,
    pub(crate) sources: Vec<(String, String)>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Mode {
    pub(crate) write: bool,
    pub(crate) diff: bool,
    pub(crate) range: Option<Span>,
    pub(crate) trace: bool,
    pub(crate) python_blocks: crate::python::Blocks,
}

enum FileOutcome {
    Clean,
    Skipped,
    Changed(Changed),
    Failed(Failed),
    Config(ConfigError),
    NotText(String),
    Left(String),
}

impl FileOutcome {
    fn external_error(rel: &str, error: &anyhow::Error) -> Self {
        if let Some(config) = error.downcast_ref::<ConfigError>() {
            return Self::Config(config.clone());
        }
        error.downcast_ref::<crate::child::Stopped>().map_or_else(
            || Self::Failed(Failed::external(rel, error)),
            |stopped| Self::Left(format!("skipped: {rel} ({stopped})")),
        )
    }
}

pub(crate) fn line_changes(before: &str, after: &str) -> (usize, usize) {
    let diff = similar::TextDiff::from_lines(before, after);
    diff.iter_all_changes()
        .fold((0, 0), |(added, removed), change| match change.tag() {
            similar::ChangeTag::Insert => (added + 1, removed),
            similar::ChangeTag::Delete => (added, removed + 1),
            similar::ChangeTag::Equal => (added, removed),
        })
}

pub(crate) fn unified_diff(rel: &str, before: &str, after: &str) -> String {
    similar::TextDiff::from_lines(before, after)
        .unified_diff()
        .context_radius(3)
        .header(&format!("a/{rel}"), &format!("b/{rel}"))
        .to_string()
}

pub(crate) fn format_file(
    root: &Path,
    resolver: &Resolver,
    path: &Path,
    rel: &str,
    text: &str,
    range: Option<Span>,
) -> Result<Option<String>> {
    let Some(kind) = Kind::detect(rel) else {
        bail!("no formatter handles {rel}");
    };
    if let Kind::External(formatter) = kind {
        let settled = settle_external(root, formatter, path, rel, text, resolver.external())?;
        return Ok(Some(settled_text(
            resolver, path, rel, text, settled, range,
        )));
    }
    let settings = resolver.resolve(path, kind.group())?;
    if settings.skip {
        return Ok(None);
    }
    let Ok(kind) = kind.with_parser(settings.options.parser) else {
        return Ok(None);
    };
    let (settled, kept) = on_large_stack(|| {
        let kept = Cell::default();
        let settled = stable::settle(text, |text| {
            format_or_leave(path, kind, text, &settings.options, &kept)
        })
        .map(|settled| left_for_template(kind, text, &settings.options, settled));
        (settled, kept.get())
    })?;
    let settled = settled?;
    if (kept == Kept::Part || matches!(settled, Settled::Clean))
        && let Some(note) = kept.note(rel)
    {
        resolver.warn(note);
    }
    Ok(Some(settled_text(
        resolver, path, rel, text, settled, range,
    )))
}

fn formatted_range(
    path: &Path,
    text: &str,
    formatted: &str,
    span: Span,
) -> std::result::Result<String, &'static str> {
    let spliced = splice_range(text, formatted, span);
    if crate::tools::keeps_code(path, text, &spliced) {
        Ok(spliced)
    } else {
        Err("needs more than the chosen lines to be formatted")
    }
}

fn settled_text(
    resolver: &Resolver,
    path: &Path,
    rel: &str,
    text: &str,
    settled: Settled,
    range: Option<Span>,
) -> String {
    match settled {
        Settled::Clean => text.to_owned(),
        Settled::Becomes {
            text: formatted, ..
        } => match range {
            Some(span) => formatted_range(path, text, &formatted, span).unwrap_or_else(|reason| {
                resolver.leave(rel, reason);
                text.to_owned()
            }),
            None => formatted,
        },
        Settled::Never => {
            resolver.warn(stable::unsettled(rel));
            text.to_owned()
        }
        Settled::Left(reason) => {
            resolver.leave(rel, &reason);
            text.to_owned()
        }
    }
}

fn settle_external(
    root: &Path,
    tool: crate::tools::Formatter,
    path: &Path,
    rel: &str,
    text: &str,
    config: &crate::config::FmtConfig,
) -> Result<Settled> {
    let format = |text: &str| crate::tools::format(tool, path, text, config);
    let first = match stable::first(text, format)? {
        Ok(first) => first,
        Err(settled) => return Ok(settled),
    };
    let caches = external_cache::Caches::open(root, vec![(tool, path.to_path_buf())], config);
    match caches.lookup_text(tool, rel, text) {
        external_cache::Cached::Known(settled) => Ok(settled),
        external_cache::Cached::Miss(pending) => {
            let settled = stable::resume(text, first, format)?;
            caches.store(tool, pending, &settled);
            Ok(settled)
        }
    }
}

fn unparsed_note(path: &str, parser: Parser) -> String {
    format!(
        "{path} is set to prettier's `{}` parser, which rasp does not support, so it was left unformatted",
        parser.name()
    )
}

fn template_note(path: &str) -> String {
    format!("{path} holds template code that a new layout could break, so it was left unformatted")
}

fn not_text_note(root: &Path, path: &str) -> Option<String> {
    let bytes = std::fs::read(root.join(path)).ok()?;
    let reason = if std::str::from_utf8(&bytes).is_err() {
        "could not be read as UTF-8 text"
    } else if bytes.contains(&0) {
        "contains a NUL byte"
    } else {
        "names another encoding than UTF-8"
    };
    Some(format!("{path} {reason}, so it was left unformatted"))
}

pub(crate) fn run(
    request: &Request<'_>,
    resolver: &Resolver,
    mode: &Mode,
    progress: &(dyn Fn(usize) + Sync),
) -> Result<Report> {
    let started = Instant::now();
    let selected = engine::select_files(request)?
        .into_iter()
        .filter(|path| !resolver.ignored(path))
        .filter(|path| {
            !std::fs::metadata(path).is_ok_and(|meta| crate::skipped::too_large(path, meta.len()))
        })
        .collect();
    let files: Vec<_> = crate::tools::in_scope(request.root, selected, true, None)?
        .into_iter()
        .filter_map(|path| {
            let rel = engine::relative(request.root, &path);
            Kind::detect(&rel)
                .filter(|kind| kind.native())
                .map(|kind| (path, rel, kind))
        })
        .collect();
    let total = files.len();
    let caches = external_caches(request.root, &files, resolver, mode);
    let (files, batched) = split_batched(files);
    let done = AtomicUsize::new(total - files.len());
    let (c_family, files) = split_small_c_family(files);
    let results = result_cache(request.root, mode);
    let (outcomes, batched_outcomes) = std::thread::scope(|scope| {
        let handles: Vec<_> = batched
            .iter()
            .map(|(tool, batch)| {
                scope.spawn(|| format_batch(*tool, batch, mode, &caches, resolver.external()))
            })
            .collect();
        let outcomes: Result<Outcomes> = on_large_stacks(|| {
            files
                .par_iter()
                .filter_map(|(path, rel, kind)| {
                    let count = done.fetch_add(1, Ordering::Relaxed) + 1;
                    if count.is_multiple_of(64) {
                        progress(count);
                    }
                    if let Kind::External(formatter) = kind {
                        return external(&caches, *formatter, path, rel, resolver.external(), mode)
                            .map(|outcome| (outcome, None));
                    }
                    if let Some(results) = &results {
                        return cached(results, resolver, mode, path, rel, *kind);
                    }
                    uncached(resolver, mode, path, rel, *kind)
                })
                .chain(clang_format_batches(&c_family).flat_map_iter(|batch| {
                    progress(done.fetch_add(batch.len(), Ordering::Relaxed) + batch.len());
                    let tool = crate::tools::Formatter::ClangFormat;
                    format_batch(tool, batch, mode, &caches, resolver.external())
                }))
                .collect()
        });
        let batched: Outcomes = handles
            .into_iter()
            .flat_map(|handle| {
                handle
                    .join()
                    .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
            })
            .collect();
        (outcomes, batched)
    });
    let outcomes = outcomes?;
    progress(total);
    let mut report = Report {
        notes: resolver.notes(),
        ..Report::default()
    };
    report.notes.extend(crate::tools::take_notes());
    let mut broken = BTreeSet::new();
    for (outcome, trace) in outcomes.into_iter().chain(batched_outcomes) {
        report.sources.extend(trace);
        match outcome {
            FileOutcome::Skipped => continue,
            FileOutcome::NotText(path) => {
                report.notes.extend(not_text_note(request.root, &path));
                continue;
            }
            FileOutcome::Left(note) => {
                report.notes.push(note);
                continue;
            }
            FileOutcome::Clean => {}
            FileOutcome::Changed(changed) => report.changed.push(changed),
            FileOutcome::Failed(failed) => report.failed.push(failed),
            FileOutcome::Config(config) => {
                if broken.insert(config.path.clone()) {
                    report.failed.push(Failed {
                        path: engine::relative(request.root, &config.path),
                        message: config.reason,
                        missing: None,
                    });
                }
            }
        }
        report.files += 1;
    }
    report.changed.sort_by(|a, b| a.path.cmp(&b.path));
    report.failed.sort_by(|a, b| a.path.cmp(&b.path));
    report.sources.sort();
    report.duration = started.elapsed();
    Ok(report)
}

fn uncached(
    resolver: &Resolver,
    mode: &Mode,
    path: &Path,
    rel: &str,
    kind: Kind,
) -> Option<(FileOutcome, Option<(String, String)>)> {
    let Some(text) = engine::read_source(path, rel) else {
        return (!engine::skip_by_name(rel)).then(|| (FileOutcome::NotText(rel.to_owned()), None));
    };
    let settings = match resolver.resolve(path, kind.group()) {
        Ok(settings) => settings,
        Err(error) => {
            let outcome = match error.downcast::<ConfigError>() {
                Ok(config) => FileOutcome::Config(config),
                Err(error) => FileOutcome::Failed(Failed {
                    path: rel.to_owned(),
                    message: format!("{error:#}"),
                    missing: None,
                }),
            };
            return Some((outcome, None));
        }
    };
    let trace = mode.trace.then(|| {
        let source = settings
            .source
            .as_ref()
            .map_or_else(|| "defaults".to_owned(), |p| p.display().to_string());
        let source = format!("{source} ({:?})", settings.origin);
        (rel.to_owned(), source)
    });
    if settings.skip {
        return Some((FileOutcome::Skipped, trace));
    }
    let kind = match kind.with_parser(settings.options.parser) {
        Ok(kind) => kind,
        Err(parser) => {
            return Some((FileOutcome::Left(unparsed_note(rel, parser)), trace));
        }
    };
    let (outcome, note) = native(path, rel, kind, &text, &settings.options, mode);
    if let Some(note) = note {
        resolver.warn(note);
    }
    Some((outcome, trace))
}

fn cached(
    results: &crate::cache::ResultCache,
    resolver: &Resolver,
    mode: &Mode,
    path: &Path,
    rel: &str,
    kind: Kind,
) -> Option<(FileOutcome, Option<(String, String)>)> {
    if engine::skip_by_name(rel) {
        return None;
    }
    let not_text = || Some((FileOutcome::NotText(rel.to_owned()), None));
    let settings = match resolver.resolve(path, kind.group()) {
        Ok(settings) => settings,
        Err(error) => {
            if engine::read_source(path, rel).is_none() {
                return not_text();
            }
            let outcome = match error.downcast::<ConfigError>() {
                Ok(config) => FileOutcome::Config(config),
                Err(error) => FileOutcome::Failed(Failed {
                    path: rel.to_owned(),
                    message: format!("{error:#}"),
                    missing: None,
                }),
            };
            return Some((outcome, None));
        }
    };
    if settings.skip && engine::read_source(path, rel).is_none() {
        return not_text();
    }
    let trace = mode.trace.then(|| {
        let source = settings
            .source
            .as_ref()
            .map_or_else(|| "defaults".to_owned(), |p| p.display().to_string());
        (rel.to_owned(), format!("{source} ({:?})", settings.origin))
    });
    if settings.skip {
        return Some((FileOutcome::Skipped, trace));
    }
    let kind = match kind.with_parser(settings.options.parser) {
        Ok(kind) => kind,
        Err(parser) => return Some((FileOutcome::Left(unparsed_note(rel, parser)), trace)),
    };
    let key = format!(
        "{rel}\n{:032x}",
        twox_hash::XxHash3_128::oneshot(
            format!(
                "{kind:?}{:?}{}",
                settings.options,
                mode.python_blocks.key(path)
            )
            .as_bytes()
        )
    );
    let mut fresh = None;
    let clean = results.get_or_compute(path, &key, |bytes| {
        let Some(text) = bytes.and_then(engine::decode) else {
            fresh = Some(FileOutcome::NotText(rel.to_owned()));
            return Some(crate::cache::Computed::skip(false));
        };
        let (outcome, note) = native(path, rel, kind, &text, &settings.options, mode);
        let is_clean = note.is_none() && matches!(outcome, FileOutcome::Clean);
        if let Some(note) = note {
            resolver.warn(note);
        }
        fresh = Some(outcome);
        Some(if is_clean {
            crate::cache::Computed::keep(true)
        } else {
            crate::cache::Computed::skip(false)
        })
    })?;
    match fresh {
        Some(outcome @ FileOutcome::NotText(_)) => Some((outcome, None)),
        Some(outcome) => Some((outcome, trace)),
        None if clean => Some((FileOutcome::Clean, trace)),
        None => None,
    }
}

fn native(
    path: &Path,
    rel: &str,
    kind: Kind,
    text: &str,
    options: &Options,
    mode: &Mode,
) -> (FileOutcome, Option<String>) {
    let kept = Cell::default();
    let settled = stable::settle(text, |text| {
        format_with_blocks(path, kind, text, options, mode, &kept)
    })
    .map(|settled| left_for_template(kind, text, options, settled));
    let note = kept.get().note(rel);
    match settled {
        Ok(Settled::Clean) if kept.get() == Kept::Page => {
            (note.map_or(FileOutcome::Clean, FileOutcome::Left), None)
        }
        Ok(settled) => {
            let outcome = finish(path, rel, text, &settled, mode);
            (outcome, note.filter(|_| kept.get() == Kept::Part))
        }
        Err(error) => {
            let failed = Failed {
                path: rel.to_owned(),
                message: format!("{error:#}"),
                missing: None,
            };
            (FileOutcome::Failed(failed), None)
        }
    }
}

fn left_for_template(kind: Kind, text: &str, options: &Options, settled: Settled) -> Settled {
    if matches!(settled, Settled::Clean) && leaves_template(kind, text, options) {
        return Settled::Left("is completed by ERB".to_owned());
    }
    settled
}

#[cfg(feature = "js")]
fn leaves_template(kind: Kind, text: &str, options: &Options) -> bool {
    let yaml = oxc::Language::Yaml;
    matches!(kind, Kind::Oxc(oxc::Language::Yaml))
        && (options.require_pragma != Some(true) || has_pragma(text))
        && erb::leaves_as_written(text, |text| oxc::format(options, yaml, text))
}

#[cfg(not(feature = "js"))]
const fn leaves_template(_: Kind, _: &str, _: &Options) -> bool {
    false
}

fn format_with_blocks(
    path: &Path,
    kind: Kind,
    text: &str,
    options: &Options,
    mode: &Mode,
    kept: &Cell<Kept>,
) -> Result<String> {
    let formatted = format_or_leave(path, kind, text, options, kept)?;
    if !matches!(kind.group(), Group::Markdown) {
        return Ok(formatted);
    }
    Ok(mode
        .python_blocks
        .format(path, &formatted, verbatim_lines)
        .unwrap_or(formatted))
}

#[cfg(not(feature = "js"))]
const fn verbatim_lines(_: &str, _: fn(&str) -> bool) -> Vec<std::ops::Range<usize>> {
    Vec::new()
}

type Outcomes = Vec<(FileOutcome, Option<(String, String)>)>;

fn external_caches(
    root: &Path,
    files: &[(PathBuf, String, Kind)],
    resolver: &Resolver,
    mode: &Mode,
) -> external_cache::Caches {
    if mode.range.is_some() {
        return external_cache::Caches::none();
    }
    let external = files
        .iter()
        .filter_map(|(path, _, kind)| match kind {
            Kind::External(tool) => Some((*tool, path.clone())),
            _ => None,
        })
        .collect();
    external_cache::Caches::open(root, external, resolver.external())
}

fn source(tool: crate::tools::Formatter, path: &Path, rel: &str) -> Option<String> {
    engine::read_source(path, rel).filter(|text| !crate::tools::is_encoded(tool, text))
}

fn external(
    caches: &external_cache::Caches,
    tool: crate::tools::Formatter,
    path: &Path,
    rel: &str,
    config: &crate::config::FmtConfig,
    mode: &Mode,
) -> Option<FileOutcome> {
    let pending = match caches.lookup(tool, path, rel) {
        external_cache::Cached::Known(Settled::Clean) => return Some(FileOutcome::Clean),
        external_cache::Cached::Known(settled) => {
            if let Some(text) = source(tool, path, rel) {
                return Some(finish(path, rel, &text, &settled, mode));
            }
            None
        }
        external_cache::Cached::Miss(pending) => pending,
    };
    let Some(text) = source(tool, path, rel) else {
        return (!engine::skip_by_name(rel)).then(|| FileOutcome::NotText(rel.to_owned()));
    };
    let settled = stable::settle(&text, |text| crate::tools::format(tool, path, text, config));
    Some(match settled {
        Ok(settled) => {
            caches.store(tool, pending, &settled);
            finish(path, rel, &text, &settled, mode)
        }
        Err(error) => FileOutcome::external_error(rel, &error),
    })
}

fn result_cache(root: &Path, mode: &Mode) -> Option<crate::cache::ResultCache> {
    (mode.range.is_none())
        .then(|| crate::cache::ResultCache::open(root, "fmt", crate::cache::namespace("fmt", &[])))
        .filter(crate::cache::ResultCache::enabled)
}

type Files = Vec<(PathBuf, String, Kind)>;

const CLANG_FORMAT_BATCHED_SIZE: u64 = 64 * 1024;

fn split_small_c_family(files: Files) -> (Files, Files) {
    files.into_iter().partition(|(path, _, kind)| {
        *kind == Kind::External(crate::tools::Formatter::ClangFormat)
            && std::fs::metadata(path).is_ok_and(|meta| meta.len() <= CLANG_FORMAT_BATCHED_SIZE)
    })
}

fn clang_format_batches(
    files: &[(PathBuf, String, Kind)],
) -> rayon::slice::Chunks<'_, (PathBuf, String, Kind)> {
    let cores = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
    files.par_chunks(files.len().div_ceil(cores * 4).clamp(1, 32))
}

fn split_batched(files: Files) -> (Files, Vec<(crate::tools::Formatter, Files)>) {
    let mut rest = files;
    let mut groups = Vec::new();
    for tool in crate::tools::BATCHED {
        let batch: Files;
        (batch, rest) = rest
            .into_iter()
            .partition(|(_, _, kind)| *kind == Kind::External(tool));
        if !batch.is_empty() {
            groups.push((tool, batch));
        }
    }
    (rest, groups)
}

fn format_batch(
    tool: crate::tools::Formatter,
    files: &[(PathBuf, String, Kind)],
    mode: &Mode,
    caches: &external_cache::Caches,
    config: &crate::config::FmtConfig,
) -> Outcomes {
    let mut outcomes = Vec::new();
    let mut active = Vec::with_capacity(files.len());
    for (path, rel, _) in files {
        let pending = match caches.lookup(tool, path, rel) {
            external_cache::Cached::Known(Settled::Clean) => {
                outcomes.push((FileOutcome::Clean, None));
                continue;
            }
            external_cache::Cached::Known(settled) => {
                if let Some(text) = source(tool, path, rel) {
                    outcomes.push((finish(path, rel, &text, &settled, mode), None));
                    continue;
                }
                None
            }
            external_cache::Cached::Miss(pending) => pending,
        };
        match source(tool, path, rel) {
            Some(text) => active.push((path, rel, Passes::new(&text), pending)),
            None if !engine::skip_by_name(rel) => {
                outcomes.push((FileOutcome::NotText(rel.clone()), None));
            }
            None => {}
        }
    }
    while !active.is_empty() {
        let sources: Vec<(&Path, &str)> = active
            .iter()
            .map(|(path, _, passes, _)| (path.as_path(), passes.latest()))
            .collect();
        let formatted = crate::tools::format_all(tool, &sources, config);
        let mut results = match formatted {
            Ok(results) => results.into_iter(),
            Err(error) => {
                outcomes.extend(
                    active
                        .iter()
                        .map(|(_, rel, ..)| (FileOutcome::external_error(rel, &error), None)),
                );
                break;
            }
        };
        let mut unsettled = Vec::new();
        for (path, rel, mut passes, pending) in active {
            let output = results
                .next()
                .unwrap_or_else(|| bail!("the formatter returned no result"));
            match passes.step(output) {
                Ok(Some(settled)) => {
                    caches.store(tool, pending, &settled);
                    outcomes.push((finish(path, rel, passes.original(), &settled, mode), None));
                }
                Ok(None) => unsettled.push((path, rel, passes, pending)),
                Err(error) => outcomes.push((FileOutcome::external_error(rel, &error), None)),
            }
        }
        active = unsettled;
    }
    outcomes
}

fn kept(rel: &str, reason: &str, mode: &Mode) -> FileOutcome {
    if mode.write {
        return FileOutcome::Left(stable::left(rel, reason));
    }
    FileOutcome::Failed(Failed {
        path: rel.to_owned(),
        message: stable::unchecked(reason),
        missing: None,
    })
}

fn finish(path: &Path, rel: &str, text: &str, settled: &Settled, mode: &Mode) -> FileOutcome {
    let formatted = match settled {
        Settled::Clean => return FileOutcome::Clean,
        Settled::Never => return FileOutcome::Left(stable::unsettled(rel)),
        Settled::Left(reason) => return kept(rel, reason, mode),
        Settled::Becomes { text, .. } => text,
    };
    let formatted = match mode.range {
        None => formatted.to_owned(),
        Some(span) => match formatted_range(path, text, formatted, span) {
            Ok(formatted) => formatted,
            Err(reason) => return kept(rel, reason, mode),
        },
    };
    if formatted == text {
        FileOutcome::Clean
    } else {
        changed(path, rel, text, &formatted, mode)
    }
}

fn changed(path: &Path, rel: &str, text: &str, formatted: &str, mode: &Mode) -> FileOutcome {
    let (added, removed) = line_changes(text, formatted);
    if mode.write
        && let Err(error) = engine::overwrite(path, text, formatted)
    {
        return FileOutcome::Failed(Failed {
            path: rel.to_owned(),
            message: error.to_string(),
            missing: None,
        });
    }
    FileOutcome::Changed(Changed {
        path: rel.to_owned(),
        added,
        removed,
        diff: mode.diff.then(|| unified_diff(rel, text, formatted)),
    })
}

#[cfg(test)]
mod tests;
