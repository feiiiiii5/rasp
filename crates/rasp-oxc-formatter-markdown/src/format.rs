use oxc_allocator::Allocator;
use oxc_diagnostics::OxcDiagnostic;
use oxc_formatter_core::{
    Document, EmbeddedIr, Format, FormatSession, FormatState, Formatted, Formatter, InputKind,
    builders::{empty_line, hard_line_break, text},
    spec::{FrontMatter, blank_front_matter, parse_page_front_matter},
    write, write_front_matter,
};
use oxc_markdown_parser::{
    Parser, Span,
    ast::{Block, Root},
};

use crate::{
    context::MarkdownFormatContext,
    options::MarkdownFormatOptions,
    print::{self, MarkdownFormatter},
    python_blocks::{nests_python_block, part_python_blocks},
    tag_lines::{join_tag_lines, outside_lines},
};

/// Parse `source_text` as a Markdown document and build its formatter IR.
///
/// # Errors
/// Returns an [`OxcDiagnostic`] when the parser reports a diagnostic.
/// CommonMark has no syntax errors, so markdown mode only fails on input-level limits;
/// MDX mode (not wired yet) will add real syntax errors.
pub fn format<'a>(
    allocator: &'a Allocator,
    source_text: &'a str,
    options: MarkdownFormatOptions,
) -> Result<Formatted<'a, MarkdownFormatContext<'a>>, OxcDiagnostic> {
    // A service-less session: front matter and fenced code stay as-is.
    // Hosts that install services (oxfmt) use [`format_with_session`].
    format_with_session(
        &FormatSession::new(allocator, InputKind::PhysicalFile),
        source_text,
        options,
    )
}

/// Like [`format()`], but on a caller-supplied [`FormatSession`]:
/// the root whose session carries the host's `SessionServices`
/// (front matter and fenced code dispatch, Tailwind sorting).
///
/// # Errors
/// Same as [`format()`].
pub fn format_with_session<'a>(
    session: &FormatSession<'a>,
    source_text: &'a str,
    options: MarkdownFormatOptions,
) -> Result<Formatted<'a, MarkdownFormatContext<'a>>, OxcDiagnostic> {
    // The envelope matrix has one decision input, the session's `InputKind`:
    // this entry is the physical-root half (owns BOM + front matter);
    // every embedded kind goes through `format_to_ir`.
    debug_assert!(
        session.input_kind() == InputKind::PhysicalFile,
        "format_with_session is the physical-root entry; embedded inputs go through format_to_ir"
    );
    let parsed = parse_physical(session.allocator(), source_text, true)?;
    let options = with_nested_python_blocks(options, &parsed);

    let context = MarkdownFormatContext::new(options, parsed.source, parsed.blanks, false)
        .with_front_matter(parsed.front_matter.is_some())
        .with_outside_lines(parsed.outside_lines);
    // A root `Document` owns a fresh Tailwind class scope (a fenced code block's classes join it)
    let session = session.with_new_tailwind_scope();
    let mut state = FormatState::new_with_session(context, session.clone());
    // Pre-allocate: measured on 19,487 real-world files (mdn content, oxc-ecosystem-ci repos),
    // 0.4x source bytes plus a 1024-element floor for small documents avoids reallocation for 97.6% of the corpus.
    let capacity = (parsed.source.len() * 2 / 5).max(1024);
    let mut buffer = Formatter::with_capacity(capacity, &mut state);

    write!(&mut buffer, FormatMarkdownRoot { parsed: &parsed });

    let elements = buffer.into_vec();
    let context = state.into_context();

    let ir = Document::new(elements, session.take_sorted_tailwind_classes());

    Ok(Formatted::new(ir, context))
}

/// [`parse_for_format`] output: the AST, plus the envelope [`format()`] prints around it.
pub struct ParsedMarkdown<'a> {
    pub root: &'a Root<'a>,
    /// Every logical blank line, in source order.
    pub blanks: &'a [Span],
    /// Normalized source every span indexes into, the front matter blanked
    /// (what the parser saw; a verbatim slice overlapping it prints the blanks, as Prettier's does).
    pub source: &'a str,
    pub outside_lines: &'a [(usize, usize)],
    /// The leading `---` / `+++` block (it is not markdown), sliced from the unblanked source.
    pub front_matter: Option<FrontMatter<'a>>,
    has_bom: bool,
}

/// Parse `source_text` the way the formatter does, for callers that inspect the AST
/// (e.g. a harness comparing what the source held against the formatted output).
///
/// [`format()`] goes through this too, so what a caller sees is exactly what gets formatted.
/// Owns the BOM split and `\r` normalization.
///
/// # Errors
/// Same as [`format()`].
pub fn parse_for_format<'a>(
    allocator: &'a Allocator,
    source_text: &'a str,
) -> Result<ParsedMarkdown<'a>, OxcDiagnostic> {
    parse_physical(allocator, source_text, false)
}

fn parse_physical<'a>(
    allocator: &'a Allocator,
    source_text: &'a str,
    parts_python_blocks: bool,
) -> Result<ParsedMarkdown<'a>, OxcDiagnostic> {
    let (has_bom, stripped) = oxc_formatter_core::spec::split_bom(source_text);
    parse_root(allocator, stripped, has_bom, parts_python_blocks).map_err(|mut err| {
        oxc_formatter_core::rebase_labels(&mut err.labels, source_text, stripped);
        err
    })
}

/// Parse `source_text` and build the formatter IR for embedding into another
/// formatter's document (dispatcher path, e.g. a ` ```md ` fence inside a JSDoc comment).
///
/// Unlike [`format()`], this:
/// - allocates from the session's shared arena and `GroupId` space, so the IR lives as long as the parent's document
/// - emits neither a BOM nor the trailing newline
///
/// `in_js_template` (markdown-in-js): code fences use `~` instead of backticks.
///
/// # Errors
/// Same as [`format()`].
pub fn format_to_ir<'a>(
    session: &FormatSession<'a>,
    source_text: &'a str,
    options: MarkdownFormatOptions,
    in_js_template: bool,
) -> Result<EmbeddedIr<'a>, OxcDiagnostic> {
    let allocator = session.allocator();
    // `FormatSession::dispatch` never hands a BOM-headed input to an embedded part
    let parsed = parse_root(allocator, source_text, false, true)?;
    if parsed.front_matter.is_some() && !session.input_kind().owns_front_matter() {
        // A fragment (a JSDoc fence) never acquires file envelope semantics:
        // refuse the whole child instead of partially treating its head as front matter.
        return Err(OxcDiagnostic::error(
            "Front matter in a Markdown fragment; the part is preserved as-is",
        ));
    }

    let options = with_nested_python_blocks(options, &parsed);
    let context = MarkdownFormatContext::new(options, parsed.source, parsed.blanks, in_js_template)
        .with_front_matter(parsed.front_matter.is_some())
        .with_outside_lines(parsed.outside_lines);
    let mut state = FormatState::new_with_session(context, session.clone());
    let mut buffer = Formatter::new(&mut state);

    write!(&mut buffer, FormatMarkdownEmbedded { parsed: &parsed });

    Ok(EmbeddedIr { ir: buffer.into_vec() })
}

fn with_nested_python_blocks(
    mut options: MarkdownFormatOptions,
    parsed: &ParsedMarkdown<'_>,
) -> MarkdownFormatOptions {
    options.python_markdown =
        options.python_markdown || nests_python_block(parsed.root, parsed.source);
    options
}

/// Parse the source into the AST, bailing out on any diagnostic.
///
/// Entries own the BOM strip; this layer assumes BOM-free input (see [`oxc_formatter_core::spec::split_bom`]).
/// The printer recurses into each level.
const MAX_NESTED_DIRECTIVES: usize = 2000;

fn directives_fit(blocks: &[Block<'_>]) -> bool {
    let mut open = vec![(blocks, 0)];
    while let Some((blocks, depth)) = open.pop() {
        if depth > MAX_NESTED_DIRECTIVES {
            return false;
        }
        for block in blocks {
            match block {
                Block::ContainerDirective(directive) => open.push((&directive.children, depth + 1)),
                Block::Blockquote(quote) => open.push((&quote.children, depth)),
                Block::List(list) => {
                    open.extend(list.children.iter().map(|item| (&item.children[..], depth)));
                }
                Block::FootnoteDefinition(note) => open.push((&note.children, depth)),
                _ => {}
            }
        }
    }
    true
}

fn parse_root<'a>(
    allocator: &'a Allocator,
    source_text: &'a str,
    has_bom: bool,
    parts_python_blocks: bool,
) -> Result<ParsedMarkdown<'a>, OxcDiagnostic> {
    // Normalize line endings BEFORE parsing:
    // the printer slices verbatim text from the source in many places (html, code, liquid, math),
    // and the IR forbids `\r`.
    let unblanked = oxc_formatter_core::normalize_newlines_in(source_text, allocator);

    // Front matter is not markdown (`---` would be a thematic break, its body a setext heading):
    // blanked, byte for byte, for the parser and the printer alike, and printed from `fm.raw` by `write_document`.
    // Blanked rather than cut off because the body may start on the closing line (`---<div>`),
    // where its column is syntax (an HTML block's indent, indented code),
    // and because every span, `blanks` and `fm.raw` then share one offset space.
    // The printer slices the blanked copy too, so that such a body line prints as the parser read it (`   <div>`),
    // not as the delimiter again.
    let front_matter = draft_front_matter(unblanked)
        .or_else(|| parse_page_front_matter(unblanked))
        .or_else(|| open_front_matter(unblanked));
    let mut source: &'a str = match &front_matter {
        Some(fm) => allocator.alloc_str(&blank_front_matter(unblanked, fm.raw.len())),
        None => unblanked,
    };

    let mut ret = Parser::new(allocator, source).parse();
    if !directives_fit(&ret.root.children) {
        return Err(OxcDiagnostic::error(format!(
            "Directives are nested more than {MAX_NESTED_DIRECTIVES} levels deep, too deep to format"
        )));
    }
    if parts_python_blocks && let Some(parted) = part_python_blocks(&ret.root, source) {
        source = allocator.alloc_str(&parted);
        ret = Parser::new(allocator, source).parse();
    }
    let mut outside_tags = Vec::new();
    while let Some((joined, tags)) = join_tag_lines(&ret.root, source, &outside_tags) {
        outside_tags = tags;
        source = allocator.alloc_str(&joined);
        ret = Parser::new(allocator, source).parse();
    }
    if let Some(diagnostic) = ret.diagnostics.first() {
        return Err(OxcDiagnostic::error(format!("Syntax error: {diagnostic}"))
            .with_label(oxc_span::Span::new(diagnostic.span.start, diagnostic.span.end)));
    }

    let root = allocator.alloc(ret.root);
    let blanks: &'a [Span] = allocator.alloc_slice_copy(&ret.blanks);

    let outside_lines = outside_lines(root, source, &outside_tags);
    let outside_lines: &'a [(usize, usize)] = allocator.alloc_slice_copy(&outside_lines);

    Ok(ParsedMarkdown { root, blanks, source, outside_lines, front_matter, has_bom })
}

/// Emits the front matter and the blocks with the final newline.
struct FormatMarkdownRoot<'b, 'a> {
    parsed: &'b ParsedMarkdown<'a>,
}

impl<'a> Format<'a, MarkdownFormatContext<'a>> for FormatMarkdownRoot<'_, 'a> {
    fn fmt(&self, f: &mut MarkdownFormatter<'_, 'a>) {
        if self.parsed.has_bom {
            write!(f, text("\u{feff}"));
        }

        write_document(self.parsed, f);

        // Prettier prints an empty document as the empty string, not `\n`.
        // POSIX convention otherwise: every formatted file ends with a newline.
        if self.parsed.front_matter.is_some() || !self.parsed.root.children.is_empty() {
            write!(f, hard_line_break());
        }
    }
}

/// Emits the front matter and the blocks only;
/// no BOM, no final newline (the parent document owns the surrounding layout).
struct FormatMarkdownEmbedded<'b, 'a> {
    parsed: &'b ParsedMarkdown<'a>,
}

impl<'a> Format<'a, MarkdownFormatContext<'a>> for FormatMarkdownEmbedded<'_, 'a> {
    fn fmt(&self, f: &mut MarkdownFormatter<'_, 'a>) {
        write_document(self.parsed, f);
    }
}

/// The front matter (a blank line after it when a body follows) and the blocks.
fn write_document<'a>(parsed: &ParsedMarkdown<'a>, f: &mut MarkdownFormatter<'_, 'a>) {
    if let Some(fm) = &parsed.front_matter {
        if fm.end_delimiter.is_empty() {
            write!(f, text(fm.raw));
        } else {
            write_front_matter(fm, &["yaml", "toml"], f);
        }
        let direct_liquid = parsed.root.children.first().is_some_and(|first| {
            matches!(first, Block::Liquid(_))
                && parsed.source[fm.raw.len()..first.span().start as usize].matches('\n').count()
                    < 2
        });
        if direct_liquid {
            write!(f, hard_line_break());
        } else if !parsed.root.children.is_empty() {
            write!(f, empty_line());
        }
    }
    print::write_root(parsed.root, f);
}

fn draft_front_matter(source: &str) -> Option<FrontMatter<'_>> {
    let start = "---\n".len();
    let mut end = start;
    for line in source.strip_prefix("---\n")?.split_inclusive('\n') {
        let line_end = line.trim_end_matches([' ', '\t', '\n']);
        if is_draft_section(line_end) {
            let value = &source[start..end.saturating_sub(1).max(start)];
            let first =
                value.lines().find(|line| !line.trim().is_empty() && !line.starts_with('#'));
            return first.is_none_or(starts_with_key).then_some(FrontMatter {
                raw: &source[..end + line_end.len()],
                value,
                start_delimiter: "---",
                end_delimiter: line_end,
                explicit_language: None,
            });
        }
        if line.starts_with("---") || line_end == "..." {
            return None;
        }
        end += line.len();
    }
    None
}

fn is_draft_section(line: &str) -> bool {
    let Some(name) = line.strip_prefix("--- ").map(|name| name.trim_start_matches(' ')) else {
        return false;
    };
    let name = name.strip_suffix('-').unwrap_or(name);
    let note = name.strip_prefix("to_be_removed_").unwrap_or(name).strip_prefix("note_");
    matches!(name, "abstract" | "middle" | "back")
        || note.is_some_and(|title| title.chars().all(|c| c.is_alphanumeric() || c == '_'))
}

fn open_front_matter(source: &str) -> Option<FrontMatter<'_>> {
    let value = source.strip_prefix("---\n")?.trim_end();
    if !value.lines().next().is_some_and(starts_with_key) || !value.lines().all(is_data_line) {
        return None;
    }
    Some(FrontMatter {
        raw: source.strip_suffix('\n').unwrap_or(source),
        value,
        start_delimiter: "---",
        end_delimiter: "",
        explicit_language: None,
    })
}

fn is_data_line(line: &str) -> bool {
    line.trim().is_empty()
        || line.starts_with([' ', '\t', '#'])
        || line == "-"
        || line.starts_with("- ")
        || starts_with_key(line)
}

fn starts_with_key(line: &str) -> bool {
    let name = |c: char| c.is_alphanumeric() || matches!(c, '_' | '-' | '.');
    line.split_once(':').is_some_and(|(key, value)| {
        !key.is_empty()
            && key.chars().all(name)
            && (value.is_empty() || value.starts_with([' ', '\t']))
    })
}
