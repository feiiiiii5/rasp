use oxc_css_parser::{ParserBuilder, ParserOptions, TemplatePlaceholder, ast::Stylesheet};

use oxc_allocator::{Allocator, ArenaVec};
use oxc_diagnostics::OxcDiagnostic;
use oxc_formatter_core::{
    Document, EmbeddedIr, Format, FormatSession, FormatState, Formatted, Formatter, InputKind,
    Placeholder,
    builders::{empty_line, hard_line_break, soft_block_indent, text},
    spec::{FrontMatter, blank_front_matter, parse_front_matter, split_bom},
    write,
};
use oxc_span::Span;

use crate::{
    comments::CssComment,
    context::CssFormatContext,
    options::{CssFormatOptions, CssVariant},
    print::{self, CssFormatter},
};

/// Parse `source_text` as a stylesheet and build its formatter IR.
///
/// # Errors
/// Returns an [`OxcDiagnostic`] when the parse produces any error, including recoverable ones.
/// `oxc-css-parser` can recover from some syntax errors, but a tree with errors cannot be formatted faithfully,
/// so a single error is enough to bail out.
pub fn format<'a>(
    allocator: &'a Allocator,
    source_text: &'a str,
    options: CssFormatOptions,
) -> Result<Formatted<'a, CssFormatContext<'a>>, OxcDiagnostic> {
    // NOTE: this wrapper labels the run `PhysicalFile` with NO services:
    // front matter is detected but kept verbatim (no dispatcher),
    // and `@apply` Tailwind classes print unsorted.
    // Hosts that want them use `format_with_session` with the services installed.
    format_with_session(
        &FormatSession::new(allocator, InputKind::PhysicalFile),
        source_text,
        options,
    )
}

/// Like [`format()`], but on a caller-supplied [`FormatSession`].
///
/// The session's dispatcher formats this document's front matter body
/// (YAML through oxfmt's native registry;
/// see `write_front_matter` for the routing and every verbatim degradation),
/// and its Tailwind sorter orders the collected `@apply` classes at finalize.
///
/// # Errors
/// Same as [`format()`].
pub fn format_with_session<'a>(
    session: &FormatSession<'a>,
    source_text: &'a str,
    options: CssFormatOptions,
) -> Result<Formatted<'a, CssFormatContext<'a>>, OxcDiagnostic> {
    // The envelope matrix has one decision input, the session's `InputKind`:
    // this entry is the physical-root half (owns BOM + front matter);
    // every embedded kind goes through `format_to_ir`.
    debug_assert!(
        session.input_kind() == InputKind::PhysicalFile,
        "format_with_session is the physical-root entry; embedded inputs go through format_to_ir"
    );
    let ParsedCss { stylesheet, comments, source, has_bom, front_matter } =
        parse_for_format(session.allocator(), source_text, options, CssRoot::Stylesheet)?;

    let context = CssFormatContext::new(options, source, comments, None);
    // A root `Document` owns a fresh Tailwind class scope
    let session = session.with_new_tailwind_scope();
    let mut state = FormatState::new_with_session(context, session.clone());
    // Pre-allocate: measured on 616 real-world files (bootstrap, vscode, saleor; css/scss/less),
    // 0.5x source bytes plus a 1024-element floor for tiny-file spikes avoids reallocation for 98% of the corpus.
    let capacity = (source.len() / 2).max(1024);
    let mut buffer = Formatter::with_capacity(capacity, &mut state);

    write!(&mut buffer, FormatCssRoot { stylesheet: &stylesheet, has_bom, front_matter });

    let elements = buffer.into_vec();
    let context = state.into_context();

    let ir = Document::new(elements, session.take_sorted_tailwind_classes());

    Ok(Formatted::new(ir, context))
}

/// [`parse_for_format`] output: the AST, plus the envelope [`format()`] prints around it.
pub struct ParsedCss<'a> {
    pub stylesheet: Stylesheet<'a>,
    /// Sorted comments; oxc-css-parser keeps them out of the AST.
    pub comments: &'a [CssComment],
    /// Normalized source every span indexes into.
    source: &'a str,
    has_bom: bool,
    front_matter: Option<FrontMatter<'a>>,
}

/// Parse `source_text` the way the formatter does, for callers that inspect the AST
/// (e.g. a harness comparing what the source held against the formatted output).
///
/// [`format()`] goes through this too, so what a caller sees is exactly what gets formatted.
/// Owns the envelope (BOM split, `\r` normalization, front matter blanking).
/// `root` is what the source is: [`format()`] parses a stylesheet, [`format_to_ir`] a fragment.
///
/// # Errors
/// Same as [`format()`].
pub fn parse_for_format<'a>(
    allocator: &'a Allocator,
    source_text: &'a str,
    options: CssFormatOptions,
    root: CssRoot,
) -> Result<ParsedCss<'a>, OxcDiagnostic> {
    let (has_bom, stripped) = split_bom(source_text);

    // A document root owns front matter;
    // the session's dispatcher decides whether its body actually formats (`write_front_matter`).
    let PreparedSource { source, parse_source, front_matter } = prepare_source(allocator, stripped);
    let masked = mask_interpolated_percentages(parse_source);
    let parse_source = masked.map_or(parse_source, |masked| allocator.alloc_str(&masked));
    let (stylesheet, comments) =
        parse_stylesheet(allocator, parse_source, options, root).map_err(|mut err| {
            oxc_formatter_core::restore_crlf_labels(&mut err.labels, stripped);
            oxc_formatter_core::rebase_labels(&mut err.labels, source_text, stripped);
            err
        })?;

    Ok(ParsedCss { stylesheet, comments, source, has_bom, front_matter })
}

fn mask_interpolated_percentages(source: &str) -> Option<String> {
    let mut masked = None;
    for (at, _) in source.match_indices('%') {
        let number = source[..at].trim_end_matches(|c: char| c.is_ascii_digit() || c == '.');
        if !number.ends_with('}') || !ends_with_block(&source[at + 1..]) {
            continue;
        }
        let line = &number[number.rfind('\n').unwrap_or(0)..];
        if line.contains("#{") && !line.contains(':') {
            masked
                .get_or_insert_with(|| source.to_owned())
                .replace_range(number.len()..=at, &"_".repeat(at + 1 - number.len()));
        }
    }
    masked
}

fn ends_with_block(mut selectors: &str) -> bool {
    while let Some(end) = selectors.find(['{', '}', ';']) {
        if !selectors[..end].ends_with('#') {
            return selectors[end..].starts_with('{');
        }
        let Some(close) = selectors[end..].find('}') else { return false };
        selectors = &selectors[end + close + 1..];
    }
    false
}

/// Parse `source_text` and build the formatter IR for embedding into another
/// formatter's document (dispatcher path, e.g. css-in-js).
///
/// Unlike [`format()`], this:
/// - allocates from the session's shared arena and `GroupId` space
/// - emits neither a BOM nor the trailing newline
/// - parses a fragment ([`CssRoot::Fragment`]), so root declarations are statements
/// - `embedded_in` is what the part is embedded in, for the parse mode and print rules that depend on it ([`CssEmbeddedIn`]);
///   JSDoc / Markdown code blocks pass `None`
///
/// `@apply` Tailwind classes go into the session's class scope (shared with the parent),
/// the parent document owns the batch sort.
///
/// # Errors
/// Same as [`format()`].
pub fn format_to_ir<'a>(
    session: &FormatSession<'a>,
    source_text: &'a str,
    options: CssFormatOptions,
    embedded_in: Option<CssEmbeddedIn>,
) -> Result<EmbeddedIr<'a>, OxcDiagnostic> {
    // `FormatSession::dispatch` never hands a BOM-headed input to an embedded part,
    // so the BOM split inside `parse_for_format` is a no-op here.
    let root = match embedded_in {
        Some(CssEmbeddedIn::CssInJsTemplate(placeholder)) => CssRoot::CssInJsTemplate(placeholder),
        _ => CssRoot::Fragment,
    };
    let ParsedCss { stylesheet, comments, source, front_matter, .. } =
        parse_for_format(session.allocator(), source_text, options, root)?;
    if front_matter.is_some() && !session.input_kind().owns_front_matter() {
        // A fragment (css-in-js, JSDoc fence) never acquires file envelope semantics:
        // refuse the whole child instead of partially treating its head as front matter.
        return Err(OxcDiagnostic::error(
            "Front matter in a CSS fragment; the part is preserved as-is",
        ));
    }

    let context = CssFormatContext::new(options, source, comments, embedded_in);
    let mut state = FormatState::new_with_session(context, session.clone());
    let mut buffer = Formatter::new(&mut state);

    write!(&mut buffer, FormatCssEmbedded { stylesheet: &stylesheet, front_matter });

    Ok(EmbeddedIr { ir: buffer.into_vec() })
}

/// What an embedded CSS part is embedded in (the host translates the parent's request into this).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CssEmbeddedIn {
    /// A css-in-js template: SCSS grammar with the host's marker for each `${}` ([`CssRoot::CssInJsTemplate`]).
    CssInJsTemplate(Placeholder<'static>),
    /// An HTML `style` attribute's value: its declarations print on one line when they fit,
    /// the last `;` only when they do not.
    HtmlStyleAttribute,
}

/// What a CSS source is parsed as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CssRoot {
    /// A file: a root declaration is an error (Css / Scss).
    Stylesheet,
    /// An embedded part (JSDoc / Markdown code block): the root parses as a block's contents,
    /// so a root declaration is a statement (AGENTS.md "Error semantics").
    Fragment,
    /// A [`Self::Fragment`] from a css-in-js template, with the host's markers ([`CssEmbeddedIn::CssInJsTemplate`]).
    CssInJsTemplate(Placeholder<'static>),
}

/// Normalized source, its front matter (when present),
/// and the copy the CSS parser actually sees
/// (front matter blanked byte-preservingly so every span, comment, and source-gap scan aligns with `source`).
struct PreparedSource<'a> {
    source: &'a str,
    parse_source: &'a str,
    front_matter: Option<FrontMatter<'a>>,
}

fn prepare_source<'a>(allocator: &'a Allocator, source_text: &'a str) -> PreparedSource<'a> {
    // NOTE: Normalize line endings BEFORE parsing like Prettier, unlike other `oxc_formatter_xxx`.
    // For CSS formatter, the printer slices verbatim text from the source in many places.
    // (comments, progid, custom properties, ...etc)
    // And a raw `\r` reaching the core `text()` builder panics.
    // Spans stay consistent because parse and print both use the normalized source.
    let source = oxc_formatter_core::normalize_newlines_in(source_text, allocator);

    // Front matter is not CSS:
    // blank it out for the parser and keep the detection for the print side
    // (verbatim or dispatched, `write_front_matter`).
    let front_matter = parse_front_matter(source);
    let parse_source: &'a str = match &front_matter {
        Some(fm) => allocator.alloc_str(&blank_front_matter(source, fm.raw.len())),
        None => source,
    };
    let parse_source = match mask_selectors(parse_source) {
        Some(masked) => allocator.alloc_str(&masked),
        None => parse_source,
    };

    PreparedSource { source, parse_source, front_matter }
}

fn mask_selectors(source: &str) -> Option<String> {
    if ![">>>", "/deep/", "()", "( "].iter().any(|text| source.contains(text)) {
        return None;
    }
    let mut masked = source.to_owned();
    let mut at = 0;
    while let Some(offset) = source[at..].find(['"', '\'', '/', '>', '(']) {
        at += offset;
        let rest = &source[at..];
        let length = match rest.as_bytes()[0] {
            quote @ (b'"' | b'\'') => string_length(rest, quote),
            _ if rest.starts_with("/*") => rest.find("*/").map_or(rest.len(), |end| end + 2),
            _ if rest.starts_with("//") => rest.find('\n').unwrap_or(rest.len()),
            _ if rest.starts_with("/deep/")
                && !source[..at].ends_with('(')
                && is_before_block(rest) =>
            {
                masked.replace_range(at..at + 6, ".xdeep");
                6
            }
            b'>' => {
                let length = rest.len() - rest.trim_start_matches('>').len();
                if length == 3 && is_before_block(rest) {
                    masked.replace_range(at + 1..at + 3, "  ");
                }
                length
            }
            b'(' if is_empty_selector_list(&source[..at], rest) => {
                masked.replace_range(at - 1..at, "_");
                1
            }
            _ => 1,
        };
        at += length;
    }
    Some(masked)
}

fn is_empty_selector_list(before: &str, rest: &str) -> bool {
    rest[1..].trim_start().starts_with(')')
        && before.rfind(':').is_some_and(|colon| {
            matches!(
                &before[colon + 1..],
                "deep" | "global" | "has" | "host" | "is" | "local" | "not" | "slotted" | "where"
            )
        })
        && is_before_block(rest)
}

fn string_length(text: &str, quote: u8) -> usize {
    let mut escaped = false;
    for (index, byte) in text.bytes().enumerate().skip(1) {
        match byte {
            _ if escaped => escaped = false,
            b'\\' => escaped = true,
            b'\n' => return index,
            _ if byte == quote => return index + 1,
            _ => {}
        }
    }
    text.len()
}

fn is_before_block(text: &str) -> bool {
    text.find(['{', '}', ';']).is_some_and(|end| text.as_bytes()[end] == b'{')
}

/// Parse the (already normalized, front-matter-blanked) source into an AST
/// and collect comments, bailing out on any error.
///
/// `parse_source` comes from [`prepare_source`]; a leading `\u{feff}` can never
/// arrive here (physical entries split the whole BOM run, `FormatSession::dispatch`
/// preserves BOM-headed embedded inputs), and this parser needs that guarantee:
/// `oxc-css-parser` strips a leading `\u{feff}` from the source itself, which
/// would desync every span from the source the printer slices.
fn parse_stylesheet<'a>(
    allocator: &'a Allocator,
    parse_source: &'a str,
    options: CssFormatOptions,
    root: CssRoot,
) -> Result<(Stylesheet<'a>, &'a [CssComment]), OxcDiagnostic> {
    debug_assert!(!parse_source.starts_with('\u{feff}'), "callers must never pass a leading BOM");

    if let Some(at) = nameless_class(parse_source.as_bytes(), options.variant) {
        return Err(OxcDiagnostic::error("Syntax error: a class name cannot start this way")
            .with_label(Span::new(at, at + 2)));
    }

    let mut parser = ParserBuilder::new(allocator, parse_source)
        .syntax(options.variant.to_css_syntax())
        .options(ParserOptions {
            // The host's marker, minus the leading backtick oxc-css-parser consumes as the placeholder sigil;
            // it closes one at a backtick too. Only valid for SCSS; oxc-css-parser asserts that.
            template_placeholder: match root {
                CssRoot::CssInJsTemplate(placeholder) => Some(TemplatePlaceholder {
                    prefix: placeholder
                        .prefix
                        .strip_prefix('`')
                        .filter(|_| placeholder.suffix == "`")
                        .expect("oxc-css-parser delimits a placeholder with backticks"),
                }),
                _ => None,
            },
            block_contents: root != CssRoot::Stylesheet,
        })
        .comments()
        .build();

    let stylesheet = parser.parse::<Stylesheet>().map_err(|error| to_diagnostic(&error))?;
    // Any recoverable error rejects the file, a root declaration included;
    // a fragment never emits one (AGENTS.md "Error semantics").
    if let Some(error) = parser.recoverable_errors().first() {
        return Err(to_diagnostic(error));
    }

    let comments: &'a [CssComment] = ArenaVec::from_iter_in(
        parser.comments().iter().map(|c| CssComment {
            span: to_span(c.span),
            inline: matches!(c.kind, oxc_css_parser::token::CommentKind::Line),
        }),
        &allocator,
    )
    .into_arena_slice();

    Ok((stylesheet, comments))
}

fn nameless_class(source: &[u8], variant: CssVariant) -> Option<u32> {
    if variant == CssVariant::Scss {
        return None;
    }
    let less = variant == CssVariant::Less;
    let starts_with = |at: usize, word: &[u8]| {
        source.get(at..at + word.len()).is_some_and(|found| found.eq_ignore_ascii_case(word))
    };
    let mut candidate = None;
    let mut in_value = false;
    let mut at = 0;
    while let Some(&byte) = source.get(at) {
        let end_of = |open: usize, close: &[u8]| {
            (at + open..source.len())
                .find(|&end| source[end..].starts_with(close))
                .map_or(source.len(), |end| end + close.len())
        };
        match byte {
            b'\\' => at += 2,
            b'/' if starts_with(at, b"/*") => at = end_of(2, b"*/"),
            b'/' if less && starts_with(at, b"//") => at = end_of(2, b"\n"),
            b'"' | b'\'' => {
                at += 1;
                while let Some(&inner) = source.get(at)
                    && inner != byte
                    && inner != b'\n'
                {
                    at += if inner == b'\\' { 2 } else { 1 };
                }
                at += 1;
            }
            b'u' | b'U' if starts_with(at, b"url(") => {
                let quoted = source[at + 4..]
                    .iter()
                    .find(|byte| !byte.is_ascii_whitespace())
                    .is_some_and(|byte| matches!(byte, b'"' | b'\''));
                at = if quoted { at + 4 } else { end_of(4, b")") };
            }
            b'.' if starts_with(at, b".-")
                && source.get(at + 2).is_none_or(|&next| {
                    !(next.is_ascii_alphabetic()
                        || matches!(next, b'-' | b'_' | b'\\')
                        || !next.is_ascii())
                }) =>
            {
                if less || !in_value {
                    return u32::try_from(at).ok();
                }
                candidate = candidate.or(Some(at));
                at += 2;
            }
            b'{' => {
                if let Some(at) = candidate {
                    return u32::try_from(at).ok();
                }
                in_value = false;
                at += 1;
            }
            b';' | b'}' => {
                candidate = None;
                in_value = false;
                at += 1;
            }
            b':' => {
                in_value = true;
                at += 1;
            }
            _ => at += 1,
        }
    }
    None
}

fn to_diagnostic(error: &oxc_css_parser::error::Error) -> OxcDiagnostic {
    OxcDiagnostic::error(format!("Syntax error: {}", error.kind)).with_label(to_span(error.span))
}

pub fn to_span(span: oxc_css_parser::Span) -> Span {
    Span::new(span.start, span.end)
}

fn write_front_matter<'a>(fm: &FrontMatter<'a>, f: &mut CssFormatter<'_, 'a>) {
    oxc_formatter_core::write_front_matter(fm, &["yaml", "toml"], f);
}

/// Emits the stylesheet followed by any trailing comments, and the final newline.
struct FormatCssRoot<'b, 'a> {
    stylesheet: &'b Stylesheet<'a>,
    has_bom: bool,
    front_matter: Option<FrontMatter<'a>>,
}

/// Whether anything (statements or comments) follows the envelope,
/// deciding the front matter/body gap and the final newline.
fn has_content(stylesheet: &Stylesheet, f: &CssFormatter<'_, '_>) -> bool {
    !stylesheet.statements.is_empty() || f.context().comments().peek().is_some()
}

impl<'a> Format<'a, CssFormatContext<'a>> for FormatCssRoot<'_, 'a> {
    fn fmt(&self, f: &mut CssFormatter<'_, 'a>) {
        if self.has_bom {
            write!(f, text("\u{feff}"));
        }

        let has_content = has_content(self.stylesheet, f);
        if let Some(fm) = &self.front_matter {
            write_front_matter(fm, f);
            if has_content {
                // Always exactly one blank line between the block and the body
                // (regardless of the source gap; measured Prettier behavior).
                write!(f, empty_line());
            } else {
                write!(f, hard_line_break());
            }
        }

        print::write_stylesheet(self.stylesheet, f);

        // POSIX convention: every formatted file ends with a newline.
        if has_content {
            write!(f, hard_line_break());
        }
    }
}

/// Emits the stylesheet only; no BOM, no final newline
/// (front matter still prints for a `VirtualDocument`, whose complete-document envelope the host hands over;
/// the surrounding layout stays the host's, but a `style` attribute's, laid out here: the host only quotes it).
struct FormatCssEmbedded<'b, 'a> {
    stylesheet: &'b Stylesheet<'a>,
    front_matter: Option<FrontMatter<'a>>,
}

impl<'a> Format<'a, CssFormatContext<'a>> for FormatCssEmbedded<'_, 'a> {
    fn fmt(&self, f: &mut CssFormatter<'_, 'a>) {
        // A `style` attribute's declarations go on their own indented lines when they break
        if f.context().is_style_attribute() {
            if has_content(self.stylesheet, f) {
                let stylesheet =
                    print::format_with(|f| print::write_stylesheet(self.stylesheet, f));
                write!(f, soft_block_indent(&stylesheet));
            }
            return;
        }
        if let Some(fm) = &self.front_matter {
            let has_content = has_content(self.stylesheet, f);
            write_front_matter(fm, f);
            if has_content {
                write!(f, empty_line());
            }
        }

        print::write_stylesheet(self.stylesheet, f);
    }
}
