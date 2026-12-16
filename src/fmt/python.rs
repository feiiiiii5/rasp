use std::path::Path;

use anyhow::{Result, anyhow};
use ruff_formatter::printer::LineEnding;
use ruff_formatter::{IndentStyle, IndentWidth, LineWidth};
use ruff_python_formatter::{PyFormatOptions, QuoteStyle, format_module_source};

use super::options::{EndOfLine, Options};

pub(super) fn format(path: &Path, text: &str, options: &Options) -> Result<String> {
    let line_ending = match options.line_ending_for(text) {
        EndOfLine::Crlf => LineEnding::CarriageReturnLineFeed,
        EndOfLine::Cr => LineEnding::CarriageReturn,
        EndOfLine::Lf | EndOfLine::Auto => LineEnding::LineFeed,
    };
    let py = PyFormatOptions::from_extension(path)
        .with_line_width(
            LineWidth::try_from(options.print_width_or(88)).map_err(|e| anyhow!("{e}"))?,
        )
        .with_indent_width(
            IndentWidth::try_from(options.tab_width_or(4)).map_err(|e| anyhow!("{e}"))?,
        )
        .with_indent_style(if options.tabs() {
            IndentStyle::Tab
        } else {
            IndentStyle::Space
        })
        .with_quote_style(if options.single_quote() {
            QuoteStyle::Single
        } else {
            QuoteStyle::Double
        })
        .with_line_ending(line_ending);
    let printed = format_module_source(text, py).map_err(|e| anyhow!("{e}"))?;
    Ok(printed.into_code())
}
