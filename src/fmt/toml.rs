use anyhow::{Result, bail};
use taplo::formatter::Options;

use crate::config::FmtStyle;

pub(super) fn format(text: &str, style: FmtStyle) -> Result<String> {
    let parsed = taplo::parser::parse(text);
    if let Some(error) = parsed.errors.first() {
        bail!("{error}");
    }
    let indent = if style.use_tabs {
        "\t".to_owned()
    } else {
        " ".repeat(usize::from(style.indent_width))
    };
    Ok(taplo::formatter::format_syntax(
        parsed.into_syntax(),
        Options {
            column_width: usize::from(style.line_width),
            indent_string: indent,
            ..Options::default()
        },
    ))
}
