use std::borrow::Cow;
use std::num::NonZeroUsize;

use anyhow::{Result, anyhow};
use markup_fmt::Language;
use markup_fmt::config::{
    FormatOptions, LanguageOptions, LayoutOptions, LineBreak, Quotes, WhitespaceSensitivity,
};

use super::options::{EndOfLine, Options, WhitespaceSensitivity as Sensitivity};

pub(super) fn format_svelte(
    text: &str,
    options: &Options,
    embedded: &dyn Fn(&str, &str) -> Option<String>,
) -> Result<String> {
    let indent = options.svelte_indent_script_and_style.unwrap_or(true);
    let format = FormatOptions {
        layout: LayoutOptions {
            print_width: usize::from(options.print_width_or(80)),
            use_tabs: options.tabs(),
            indent_width: usize::from(options.tab_width_or(2)),
            line_break: match options.line_ending_for(text) {
                EndOfLine::Crlf => LineBreak::Crlf,
                _ => LineBreak::Lf,
            },
        },
        language: LanguageOptions {
            quotes: Quotes::Double,
            script_indent: indent,
            style_indent: indent,
            closing_bracket_same_line: options.bracket_same_line.unwrap_or(false),
            max_attrs_per_line: options
                .single_attribute_per_line
                .unwrap_or(false)
                .then_some(NonZeroUsize::MIN),
            whitespace_sensitivity: match options.html_whitespace_sensitivity {
                Some(Sensitivity::Strict) => WhitespaceSensitivity::Strict,
                Some(Sensitivity::Ignore) => WhitespaceSensitivity::Ignore,
                _ => WhitespaceSensitivity::Css,
            },
            html_void_self_closing: Some(true),
            ignore_comment_directive: "prettier-ignore".to_owned(),
            ..LanguageOptions::default()
        },
    };
    let formatted = markup_fmt::format_text(text, Language::Svelte, &format, |code, hints| {
        Ok(embedded(hints.ext, code).map_or(Cow::Borrowed(code), Cow::Owned))
    })
    .map_err(|e| anyhow!("{e:?}"))?;
    Ok(if formatted.contains('\0') && !text.contains('\0') {
        formatted.replace('\0', "")
    } else {
        formatted
    })
}
