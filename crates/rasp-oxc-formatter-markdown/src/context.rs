use std::cell::{Cell, OnceCell, RefCell};

use oxc_formatter_core::{FormatContext, SourceText};
use oxc_markdown_parser::Span;

use crate::options::MarkdownFormatOptions;

/// What a line that ends one of the directives around a block looks like.
#[derive(Clone, Copy, Debug)]
pub struct DirectiveAround {
    pub column: usize,
    pub quotes: usize,
    /// Those of the shortest opening line.
    pub colons: usize,
}

/// Formatting context for Markdown.
pub struct MarkdownFormatContext<'a> {
    options: MarkdownFormatOptions,
    source_text: SourceText<'a>,
    /// Every logical blank line, in source order (`ParserReturn::blanks`).
    /// Blank runs between siblings carry meaning (loose lists, HTML verbatim boundaries),
    /// so the printer consults this table instead of rescanning the source.
    blanks: &'a [Span],
    /// Enclosing lists, outermost first.
    /// Prettier reads these off `path.ancestors`; this printer has no path, so containers push as they descend.
    lists: RefCell<Vec<ListFrame>>,
    /// Enclosing nodes whose content never wraps (ATX heading, link text).
    no_wrap_depth: Cell<u32>,
    /// Enclosing `Emphasis` nodes (marker choice for nested emphasis).
    emphasis_depth: Cell<u32>,
    /// Enclosing `Emphasis` or `Strong` nodes (delimiter-run escaping applies inside).
    delimiter_depth: Cell<u32>,
    /// How the current source line's text is printed (see `Raw`).
    /// Switched by `collect_inlines` at every line break it meets, in every recursion (nested content sees its own breaks):
    /// a line's mode is decided where the walk reaches it, so a new inline construct or recursion site must switch it too,
    /// or lines inside it keep the mode of the line they started on.
    raw_text: Cell<Raw>,
    /// Per code span of the current phrasing content (by span start, sorted):
    /// the backtick run lengths (bit `n - 1` for a run of `n`) that are literal text before it;
    /// its fence must avoid them.
    code_span_literal_runs: RefCell<Vec<(u32, u64)>>,
    /// The current phrasing content's opaque source spans
    /// (code spans, HTML, autolinks, math, liquid, wiki links, link labels and titles),
    /// in source order; `true` marks code spans. Wrapping never cuts inside one.
    /// Both tables are refilled by every `inline::collect_phrasing`.
    opaque_spans: RefCell<Vec<(Span, bool)>>,
    /// Emphasis markers are printed as written: normalizing them would change what pairs.
    literal_markers: Cell<bool>,
    /// Embedded in a JS template literal: code fences use `~`.
    in_js_template: bool,
    has_front_matter: bool,
    lazy_closing_fence: Cell<Option<(u32, Span)>>,
    containers: RefCell<Vec<(usize, Container)>>,
    child_offset: Cell<usize>,
    outside_lines: &'a [(usize, usize)],
    behind_checkbox: Cell<bool>,
    reference_escapes: Cell<bool>,
    in_directive: Cell<Option<DirectiveAround>>,
    in_tight_item: Cell<bool>,
    directive_ends: OnceCell<Vec<u32>>,
}

#[derive(Clone, Copy)]
pub enum Container {
    Quote,
    Indent(usize),
}

/// Whether text is printed as written, newlines included.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Raw {
    #[default]
    No,
    /// Inside a paragraph where wrapping could form a wiki link (`[[` ... `]]` across texts).
    Text,
    /// On a dialect shape line, where emphasis markers stay as written too.
    Line,
}

/// What a list's descendants need to know about it.
#[derive(Clone, Copy, Debug)]
pub struct ListFrame {
    /// The list prints the alternate marker (`*` / `)`), and its thematic breaks `---` instead of `***`.
    pub alternate_marker: bool,
    /// Prettier's `isAligned`; an unaligned ancestor makes every descendant list unaligned.
    pub aligned: bool,
}

impl<'a> MarkdownFormatContext<'a> {
    pub fn new(
        options: MarkdownFormatOptions,
        source_code: &'a str,
        blanks: &'a [Span],
        in_js_template: bool,
    ) -> Self {
        Self {
            options,
            source_text: SourceText::new(source_code),
            blanks,
            lists: RefCell::new(Vec::new()),
            no_wrap_depth: Cell::new(0),
            emphasis_depth: Cell::new(0),
            delimiter_depth: Cell::new(0),
            raw_text: Cell::new(Raw::No),
            code_span_literal_runs: RefCell::new(Vec::new()),
            opaque_spans: RefCell::new(Vec::new()),
            literal_markers: Cell::new(false),
            in_js_template,
            has_front_matter: false,
            lazy_closing_fence: Cell::new(None),
            containers: RefCell::new(Vec::new()),
            child_offset: Cell::new(0),
            outside_lines: &[],
            behind_checkbox: Cell::new(false),
            reference_escapes: Cell::new(false),
            in_directive: Cell::new(None),
            in_tight_item: Cell::new(false),
            directive_ends: OnceCell::new(),
        }
    }

    #[must_use]
    pub fn with_outside_lines(mut self, outside_lines: &'a [(usize, usize)]) -> Self {
        self.outside_lines = outside_lines;
        self
    }

    pub fn outside_prefix(&self, start: u32) -> Option<String> {
        let line =
            self.outside_lines.binary_search_by_key(&(start as usize), |line| line.0).ok()?;
        let (_, depth) = self.outside_lines[line];
        let mut prefix = String::new();
        for (offset, container) in self.containers.borrow().iter().take(depth) {
            prefix.extend(std::iter::repeat_n(' ', *offset));
            match container {
                Container::Quote => prefix.push_str("> "),
                Container::Indent(width) => prefix.extend(std::iter::repeat_n(' ', *width)),
            }
        }
        Some(prefix)
    }

    #[must_use]
    pub fn with_front_matter(mut self, has_front_matter: bool) -> Self {
        self.has_front_matter = has_front_matter;
        self
    }

    pub fn has_front_matter(&self) -> bool {
        self.has_front_matter
    }

    /// Returns the source text with the arena lifetime (vs the trait's borrow-elided `&str`).
    /// Slices taken via this method carry the `'a` lifetime,
    /// so they don't have to be re-allocated for `text(...)`.
    pub fn source_text(&self) -> SourceText<'a> {
        self.source_text
    }

    pub fn slice(&self, span: Span) -> &'a str {
        self.source_text.slice_range(span.start, span.end)
    }

    /// Whether a logical blank line lies between two sibling spans.
    ///
    /// Prettier compares `previous.position.end.line + 1 < node.position.start.line`;
    /// the parser's blank table answers the same question without line numbers,
    /// and already ignores lines inside fenced blocks.
    pub fn has_blank_between(&self, prev_end: u32, next_start: u32) -> bool {
        // A blank that starts where the previous node ends is on that node's last line
        // (a blockquote's bare `>` line), not a line between the two.
        let i = self.blanks.partition_point(|blank| blank.start <= prev_end);
        self.blanks.get(i).is_some_and(|blank| blank.start < next_start)
    }

    pub fn lists(&self) -> &RefCell<Vec<ListFrame>> {
        &self.lists
    }

    pub fn no_wrap_depth(&self) -> &Cell<u32> {
        &self.no_wrap_depth
    }

    pub fn emphasis_depth(&self) -> &Cell<u32> {
        &self.emphasis_depth
    }

    pub fn delimiter_depth(&self) -> &Cell<u32> {
        &self.delimiter_depth
    }

    pub fn raw_text(&self) -> &Cell<Raw> {
        &self.raw_text
    }

    pub fn code_span_literal_runs(&self) -> &RefCell<Vec<(u32, u64)>> {
        &self.code_span_literal_runs
    }

    pub fn opaque_spans(&self) -> &RefCell<Vec<(Span, bool)>> {
        &self.opaque_spans
    }

    pub fn literal_markers(&self) -> &Cell<bool> {
        &self.literal_markers
    }

    pub fn in_js_template(&self) -> bool {
        self.in_js_template
    }

    pub fn lazy_closing_fence(&self) -> &Cell<Option<(u32, Span)>> {
        &self.lazy_closing_fence
    }

    pub fn outer_indent(&self) -> Option<usize> {
        self.containers.borrow().first().map(|(_, container)| match container {
            Container::Quote => 0,
            Container::Indent(width) => *width,
        })
    }

    pub fn enter_container(&self, container: Container) {
        self.containers.borrow_mut().push((self.child_offset.replace(0), container));
    }

    pub fn leave_container(&self) {
        if let Some((offset, _)) = self.containers.borrow_mut().pop() {
            self.child_offset.set(offset);
        }
    }

    pub fn child_offset(&self) -> &Cell<usize> {
        &self.child_offset
    }

    pub fn behind_checkbox(&self) -> &Cell<bool> {
        &self.behind_checkbox
    }

    pub fn reference_escapes(&self) -> &Cell<bool> {
        &self.reference_escapes
    }

    /// The directive around this block, `None` in a list in it.
    pub fn in_directive(&self) -> &Cell<Option<DirectiveAround>> {
        &self.in_directive
    }

    /// The directive stands in a list item without empty lines.
    pub fn in_tight_item(&self) -> &Cell<bool> {
        &self.in_tight_item
    }

    pub fn quotes(&self) -> usize {
        let containers = self.containers.borrow();
        containers.iter().filter(|(_, container)| matches!(container, Container::Quote)).count()
    }

    /// Where the source holds a line of only `:::` behind spaces and quote markers, sorted.
    pub fn directive_ends(&self) -> &[u32] {
        self.directive_ends.get_or_init(|| {
            let to_u32 = |at: usize| u32::try_from(at).unwrap_or(u32::MAX);
            let mut ends = Vec::new();
            let mut start = 0;
            for line in self.source_text.as_str().split_inclusive('\n') {
                let colons = line.trim_start_matches([' ', '\t', '>']);
                if colons.starts_with(":::") && colons.trim_end().bytes().all(|b| b == b':') {
                    ends.push(start + to_u32(line.len() - colons.len()));
                }
                start += to_u32(line.len());
            }
            ends
        })
    }
}

impl FormatContext for MarkdownFormatContext<'_> {
    type Options = MarkdownFormatOptions;

    fn options(&self) -> &Self::Options {
        &self.options
    }

    fn source_code(&self) -> &str {
        &self.source_text
    }
}
