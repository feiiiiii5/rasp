use anyhow::{Result, anyhow};
use dprint_plugin_markdown::configuration::{Configuration, ConfigurationBuilder, TextWrap};
use dprint_plugin_markdown::{ArenaPool, format_text};

use crate::config::FmtStyle;

pub(super) struct Engine {
    config: Configuration,
    arena: ArenaPool,
}

impl std::fmt::Debug for Engine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MarkdownEngine").finish_non_exhaustive()
    }
}

impl Engine {
    pub(super) fn new(style: FmtStyle) -> Self {
        let config = ConfigurationBuilder::new()
            .line_width(u32::from(style.line_width))
            .text_wrap(TextWrap::Maintain)
            .build();
        Self {
            config,
            arena: ArenaPool::new(),
        }
    }

    pub(super) fn format(
        &self,
        text: &str,
        embedded: &dyn Fn(&str, &str) -> Option<String>,
    ) -> Result<String> {
        let formatted = format_text(text, &self.config, &self.arena, |tag, code, _width| {
            Ok(embedded(tag, code).filter(|out| out != code))
        })
        .map_err(|e| anyhow!("{e}"))?;
        Ok(formatted.unwrap_or_else(|| text.to_owned()))
    }
}
