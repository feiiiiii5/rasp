use anyhow::{Result, anyhow};
use malva::Syntax;
use malva::config::{FormatOptions, LanguageOptions, LayoutOptions, Quotes};

use super::CssSyntax;
use crate::config::{FmtStyle, QuoteStyle};

pub(super) fn options(style: FmtStyle) -> FormatOptions {
    FormatOptions {
        layout: LayoutOptions {
            print_width: usize::from(style.line_width),
            use_tabs: style.use_tabs,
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
    }
}

pub(super) fn format(text: &str, syntax: CssSyntax, style: FmtStyle) -> Result<String> {
    let syntax = match syntax {
        CssSyntax::Css => Syntax::Css,
        CssSyntax::Scss => Syntax::Scss,
        CssSyntax::Less => Syntax::Less,
    };
    malva::format_text(text, syntax, &options(style)).map_err(|e| anyhow!("{e:?}"))
}
