use std::path::Path;

use anyhow::{Result, anyhow};
use ruff_formatter::{IndentStyle, IndentWidth, LineWidth};
use ruff_python_formatter::{PyFormatOptions, QuoteStyle, format_module_source};

use crate::config::{self, FmtStyle};

pub(super) fn format(path: &Path, text: &str, style: FmtStyle) -> Result<String> {
    let options = PyFormatOptions::from_extension(path)
        .with_line_width(LineWidth::try_from(style.line_width).map_err(|e| anyhow!("{e}"))?)
        .with_indent_width(IndentWidth::try_from(style.indent_width).map_err(|e| anyhow!("{e}"))?)
        .with_indent_style(if style.use_tabs {
            IndentStyle::Tab
        } else {
            IndentStyle::Space
        })
        .with_quote_style(match style.quote_style {
            config::QuoteStyle::Double => QuoteStyle::Double,
            config::QuoteStyle::Single => QuoteStyle::Single,
        });
    let printed = format_module_source(text, options).map_err(|e| anyhow!("{e}"))?;
    Ok(printed.into_code())
}
