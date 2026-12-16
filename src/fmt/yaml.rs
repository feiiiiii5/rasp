use anyhow::{Result, anyhow};
use pretty_yaml::config::{FormatOptions, LanguageOptions, LayoutOptions, Quotes};

use crate::config::{FmtStyle, QuoteStyle};

pub(super) fn format(text: &str, style: FmtStyle) -> Result<String> {
    let options = FormatOptions {
        layout: LayoutOptions {
            print_width: usize::from(style.line_width),
            indent_width: usize::from(style.indent_width),
            ..LayoutOptions::default()
        },
        language: LanguageOptions {
            quotes: match style.quote_style {
                QuoteStyle::Double => Quotes::PreferDouble,
                QuoteStyle::Single => Quotes::PreferSingle,
            },
            ..LanguageOptions::default()
        },
    };
    pretty_yaml::format_text(text, &options).map_err(|e| anyhow!("{e}"))
}
