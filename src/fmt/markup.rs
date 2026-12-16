use std::borrow::Cow;

use anyhow::{Result, anyhow};
use markup_fmt::Language;
use markup_fmt::config::{FormatOptions, LanguageOptions, LayoutOptions, Quotes};

use super::MarkupLang;
use crate::config::{FmtStyle, QuoteStyle};

pub(super) fn format(
    text: &str,
    lang: MarkupLang,
    style: FmtStyle,
    embedded: &dyn Fn(&str, &str) -> Option<String>,
) -> Result<String> {
    let language = match lang {
        MarkupLang::Html => Language::Html,
        MarkupLang::Vue => Language::Vue,
        MarkupLang::Svelte => Language::Svelte,
        MarkupLang::Astro => Language::Astro,
    };
    let options = FormatOptions {
        layout: LayoutOptions {
            print_width: usize::from(style.line_width),
            use_tabs: style.use_tabs,
            indent_width: usize::from(style.indent_width),
            ..LayoutOptions::default()
        },
        language: LanguageOptions {
            quotes: match style.quote_style {
                QuoteStyle::Double => Quotes::Double,
                QuoteStyle::Single => Quotes::Single,
            },
            ..LanguageOptions::default()
        },
    };
    markup_fmt::format_text(text, language, &options, |code, hints| {
        Ok(embedded(hints.ext, code).map_or(Cow::Borrowed(code), Cow::Owned))
    })
    .map_err(|e| anyhow!("{e:?}"))
}
