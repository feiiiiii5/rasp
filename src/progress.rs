use std::io::IsTerminal;
use std::time::Duration;

use indicatif::{ProgressBar, ProgressStyle};

use crate::style::{in_ci, thousands};

const FRAMES: &[&str] = &["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏", "✓"];

#[derive(Debug)]
pub(crate) struct Spinner {
    bar: Option<ProgressBar>,
}

impl Spinner {
    #[expect(
        clippy::literal_string_with_formatting_args,
        reason = "indicatif template placeholders, not format args"
    )]
    pub(crate) fn start(message: &str, enabled: bool) -> Self {
        if !enabled || !std::io::stderr().is_terminal() || in_ci() {
            return Self { bar: None };
        }
        let bar = ProgressBar::new_spinner();
        let style = ProgressStyle::with_template("{spinner:.cyan} {msg} {elapsed:.dim}")
            .map_or_else(
                |_| ProgressStyle::default_spinner(),
                |style| style.tick_strings(FRAMES),
            );
        bar.set_style(style);
        bar.set_message(message.to_owned());
        bar.enable_steady_tick(Duration::from_millis(60));
        Self { bar: Some(bar) }
    }

    pub(crate) fn files(&self, done: usize) {
        if let Some(bar) = &self.bar {
            bar.set_message(format!("checking {} files", thousands(done)));
        }
    }

    pub(crate) fn finish(&self) {
        if let Some(bar) = &self.bar {
            bar.finish_and_clear();
        }
    }
}

impl Drop for Spinner {
    fn drop(&mut self) {
        self.finish();
    }
}
