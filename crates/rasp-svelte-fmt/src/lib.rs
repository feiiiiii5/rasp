mod code;
mod doc;
mod parser;
mod pattern;
mod printer;
mod scan;
mod tree;

use std::fmt;

use oxc_allocator::{Allocator, ArenaVec};
use oxc_formatter_core::{
    Document, FormatElement, IndentStyle, IndentWidth, LineEnding, PrintWidth, PrinterOptions,
};

pub type Embed<'a, 'e> = dyn Fn(Code<'_>, &'a str) -> Option<Vec<FormatElement<'a>>> + 'e;

pub type AlwaysPlain<'e> = dyn Fn(&str) -> bool + 'e;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Code<'l> {
    Expression {
        typescript: bool,
        single_quote: bool,
    },
    Script {
        typescript: bool,
    },
    Json,
    Style(&'l str),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Options,
    Scripts,
    Markup,
    Styles,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sensitivity {
    Css,
    Strict,
    Ignore,
}

#[derive(Clone, Debug)]
pub struct SvelteOptions {
    pub print_width: u16,
    pub indent_width: u8,
    pub use_tabs: bool,
    pub crlf: bool,
    pub bracket_same_line: bool,
    pub single_attribute_per_line: bool,
    pub allow_shorthand: bool,
    pub indent_script_and_style: bool,
    pub whitespace_sensitivity: Sensitivity,
    pub sections: Vec<Section>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SvelteError {
    pub message: String,
    pub line: usize,
    pub column: usize,
}

impl fmt::Display for SvelteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} at {}:{}", self.message, self.line, self.column)
    }
}

impl std::error::Error for SvelteError {}

fn is_ts(lang: &str) -> bool {
    lang.strip_prefix("ts")
        .is_some_and(|rest| !rest.starts_with(|c: char| c.is_alphanumeric() || c == '_'))
}

fn mentions_typescript(text: &str) -> bool {
    let outside_of_comments = text.split("<!--").enumerate().map(|(index, part)| {
        if index == 0 {
            part
        } else {
            part.split_once("-->").map_or("", |(_, after)| after)
        }
    });
    outside_of_comments
        .flat_map(|part| part.split("<script").skip(1))
        .any(|tag| {
            let tag = tag.split_once('>').map_or(tag, |(tag, _)| tag);
            tag.match_indices("lang=").any(|(at, _)| {
                let value = tag.get(at + 5..).unwrap_or_default();
                tag.get(..at)
                    .is_some_and(|before| before.ends_with(char::is_whitespace))
                    && is_ts(value.trim_start_matches(['"', '\'']))
            })
        })
}

fn is_typescript(root: &tree::Root<'_>, text: &str) -> bool {
    [&root.module, &root.instance]
        .into_iter()
        .flatten()
        .filter_map(|part| tree::attribute_text(&part.attributes, "lang"))
        .any(is_ts)
        || mentions_typescript(text)
}

fn unix_lines(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

pub fn format_svelte<'a>(
    allocator: &'a Allocator,
    source: &str,
    options: &SvelteOptions,
    embed: &Embed<'a, '_>,
    always_plain: &AlwaysPlain<'_>,
) -> Result<String, SvelteError> {
    let before = |c: char| c.is_ascii_whitespace() || c == '\u{feff}';
    let after = |c: char| c.is_whitespace() || c == '\u{feff}';
    let trimmed = source.trim_start_matches(before).trim_end_matches(after);
    let lead = source.len() - source.trim_start_matches(before).len();
    let lead = unix_lines(source.get(..lead).unwrap_or_default());
    let text: &'a str = if trimmed.contains('\r') {
        allocator.alloc_str(&unix_lines(trimmed))
    } else {
        allocator.alloc_str(trimmed)
    };
    let root = parser::parse(text).map_err(|error| {
        let before = text.get(..error.at).unwrap_or_default();
        let line = lead.matches('\n').count() + before.matches('\n').count() + 1;
        SvelteError {
            message: error.message,
            line,
            column: before
                .rsplit('\n')
                .next()
                .unwrap_or_default()
                .chars()
                .count()
                + 1,
        }
    })?;
    let preserve_whitespace = matches!(
        &root.options,
        Some(tree::Node { kind: tree::Kind::Element(element), .. })
            if element.attributes.iter().any(|attribute| matches!(
                attribute.kind,
                tree::AttributeKind::Named {
                    name: "preserveWhitespace",
                    value: tree::Value::None | tree::Value::Expression("true"),
                }
            ))
    );
    let mut printer = printer::Printer {
        allocator,
        text,
        options,
        embed,
        always_plain,
        typescript: is_typescript(&root, text),
        preserve_whitespace,
        ignore_next: false,
        embed_ignored: false,
        ignore_range: false,
    };
    let doc = printer.root(root);
    let indent_width = IndentWidth::try_from(options.indent_width).unwrap_or_default();
    let mut elements = Vec::new();
    doc.lower(
        indent_width,
        usize::from(options.print_width),
        &mut elements,
    );
    let elements = ArenaVec::from_iter_in(elements, &allocator);
    let printer_options = PrinterOptions {
        indent_width,
        print_width: PrintWidth::new(u32::from(options.print_width)),
        line_ending: if options.crlf {
            LineEnding::Crlf
        } else {
            LineEnding::Lf
        },
        indent_style: if options.use_tabs {
            IndentStyle::Tab
        } else {
            IndentStyle::Space
        },
    };
    Document::new(elements, Vec::new())
        .print(text.len(), printer_options)
        .map(|printed| {
            let mark = if source.starts_with('\u{feff}') {
                "\u{feff}"
            } else {
                ""
            };
            let kept = match (preserve_whitespace, options.crlf) {
                (false, _) => String::new(),
                (true, false) => lead.replace('\u{feff}', ""),
                (true, true) => lead.replace('\u{feff}', "").replace('\n', "\r\n"),
            };
            format!("{mark}{kept}{}", printed.into_code())
        })
        .map_err(|error| SvelteError {
            message: format!("failed to print: {error}"),
            line: 1,
            column: 1,
        })
}
