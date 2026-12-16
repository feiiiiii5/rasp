use std::path::Path;

use anyhow::{Result, anyhow};
use dprint_plugin_typescript::configuration::{
    Configuration, ConfigurationBuilder, QuoteStyle, TrailingCommas,
};
use dprint_plugin_typescript::{FormatMemory, FormatTextOptions, format_text};

use crate::config::{self, FmtStyle};

pub(super) struct Engine {
    config: Configuration,
    memory: FormatMemory,
}

impl std::fmt::Debug for Engine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ScriptEngine").finish_non_exhaustive()
    }
}

impl Engine {
    pub(super) fn new(style: FmtStyle) -> Self {
        let config = ConfigurationBuilder::new()
            .line_width(u32::from(style.line_width))
            .indent_width(style.indent_width)
            .use_tabs(style.use_tabs)
            .quote_style(match style.quote_style {
                config::QuoteStyle::Double => QuoteStyle::PreferDouble,
                config::QuoteStyle::Single => QuoteStyle::PreferSingle,
            })
            .trailing_commas(TrailingCommas::OnlyMultiLine)
            .build();
        Self {
            config,
            memory: FormatMemory::new(),
        }
    }

    pub(super) fn format(&self, path: &Path, text: &str) -> Result<String> {
        let formatted = format_text(FormatTextOptions {
            path,
            extension: None,
            text,
            config: &self.config,
            external_formatter: None,
            memory: &self.memory,
        })
        .map_err(|e| anyhow!("{e}"))?;
        Ok(formatted.unwrap_or_else(|| text.to_owned()))
    }
}
