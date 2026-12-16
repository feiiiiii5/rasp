#[cfg(feature = "python")]
mod python;
#[cfg(feature = "js")]
mod script;

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use anyhow::Result;
use rayon::prelude::*;

use crate::diagnostic::{Diagnostic, Finding, Severity};
use crate::engine::{self, Outcome, Plan, Request};

#[derive(Debug, Default)]
pub(crate) struct Linted {
    pub(crate) findings: Vec<(String, Finding)>,
    pub(crate) rewritten: Option<String>,
    pub(crate) fixes: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Linter {
    #[cfg(feature = "python")]
    Python,
    #[cfg(feature = "js")]
    Script,
}

impl Linter {
    fn detect(rel: &str) -> Option<Self> {
        match crate::fmt::extension(rel).as_str() {
            #[cfg(feature = "python")]
            "py" | "pyi" => Some(Self::Python),
            #[cfg(feature = "js")]
            "js" | "jsx" | "mjs" | "cjs" | "ts" | "tsx" | "mts" | "cts" => Some(Self::Script),
            _ => None,
        }
    }

    fn lint(self, path: &Path, text: &str, fix: bool) -> Linted {
        match self {
            #[cfg(feature = "python")]
            Self::Python => python::lint(path, text, fix),
            #[cfg(feature = "js")]
            Self::Script => script::lint(path, text, fix),
        }
    }
}

pub(crate) fn run(request: &Request<'_>, progress: &(dyn Fn(usize) + Sync)) -> Result<Outcome> {
    let started = Instant::now();
    let plan = Plan::new(request.config, &request.rule_filter)?;
    let files: Vec<_> = engine::select_files(request)?
        .into_iter()
        .filter_map(|path| {
            let rel = engine::relative(request.root, &path);
            Linter::detect(&rel).map(|linter| (path, rel, linter))
        })
        .collect();
    let done = AtomicUsize::new(0);
    let fixed_files = AtomicUsize::new(0);
    let fixes_applied = AtomicUsize::new(0);
    let mut diagnostics: Vec<Diagnostic> = files
        .par_iter()
        .flat_map_iter(|(path, rel, linter)| {
            let count = done.fetch_add(1, Ordering::Relaxed) + 1;
            if count.is_multiple_of(64) {
                progress(count);
            }
            let Some(mut text) = engine::read_source(path, rel) else {
                return Vec::new();
            };
            let linted = linter.lint(path, &text, request.fix);
            if let Some(updated) = linted.rewritten
                && std::fs::write(path, &updated).is_ok()
            {
                _ = fixed_files.fetch_add(1, Ordering::Relaxed);
                _ = fixes_applied.fetch_add(linted.fixes, Ordering::Relaxed);
                text = updated;
            }
            let tagged = linted
                .findings
                .into_iter()
                .filter_map(|(rule, finding)| {
                    let level = plan.engine_level(&rule, rel);
                    (level != Severity::Off).then_some((rule, level, finding))
                })
                .collect();
            engine::to_diagnostics(rel, &text, tagged)
        })
        .collect();
    progress(files.len());
    engine::sort(&mut diagnostics);
    Ok(Outcome {
        diagnostics,
        files_checked: files.len(),
        files_fixed: fixed_files.into_inner(),
        fixes_applied: fixes_applied.into_inner(),
        duration: started.elapsed(),
    })
}

#[cfg(test)]
mod tests;
