use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use anyhow::Result;
use rayon::prelude::*;

use crate::diagnostic::{Diagnostic, Finding, Severity};
use crate::engine::{self, Outcome, Plan, Request};

pub(crate) const RULE: &str = "typos";

#[cfg(feature = "spell")]
pub(crate) fn find(text: &str) -> Vec<Finding> {
    use std::sync::LazyLock;

    static TOKENIZER: LazyLock<typos::tokens::Tokenizer> =
        LazyLock::new(typos::tokens::Tokenizer::new);
    static DICTIONARY: LazyLock<typos_cli::dict::BuiltIn> =
        LazyLock::new(|| typos_cli::dict::BuiltIn::new(typos_cli::config::Locale::En));
    typos::check_str(text, &TOKENIZER, &*DICTIONARY)
        .filter_map(|typo| {
            let start = typo.byte_offset;
            let end = start + typo.typo.len();
            match typo.corrections {
                typos::Status::Valid => None,
                typos::Status::Invalid => Some(Finding::new(
                    start,
                    end,
                    format!("`{}` is disallowed", typo.typo),
                )),
                typos::Status::Corrections(corrections) => {
                    let list = corrections
                        .iter()
                        .map(|c| format!("`{c}`"))
                        .collect::<Vec<_>>()
                        .join(", ");
                    let finding =
                        Finding::new(start, end, format!("`{}` should be {list}", typo.typo));
                    Some(match corrections.as_slice() {
                        [only] => finding.with_fix(only.as_ref()),
                        _ => finding,
                    })
                }
            }
        })
        .collect()
}

#[cfg(not(feature = "spell"))]
pub(crate) const fn find(_text: &str) -> Vec<Finding> {
    Vec::new()
}

pub(crate) fn run(request: &Request<'_>, progress: &(dyn Fn(usize) + Sync)) -> Result<Outcome> {
    let started = Instant::now();
    let plan = Plan::new(request.config, &request.rule_filter)?;
    let files = engine::select_files(request)?;
    let done = AtomicUsize::new(0);
    let fixed_files = AtomicUsize::new(0);
    let fixes_applied = AtomicUsize::new(0);
    let mut diagnostics: Vec<Diagnostic> = files
        .par_iter()
        .flat_map_iter(|path| {
            let count = done.fetch_add(1, Ordering::Relaxed) + 1;
            if count.is_multiple_of(64) {
                progress(count);
            }
            let rel = engine::relative(request.root, path);
            let level = plan.engine_level(RULE, &rel);
            let Some(mut text) = engine::read_source(path, &rel).filter(|_| level != Severity::Off)
            else {
                return Vec::new();
            };
            let mut found = find(&text);
            if request.fix {
                let edits: Vec<_> = found.iter().filter_map(|f| f.fix.clone()).collect();
                let count = edits.len();
                if let Some(updated) = engine::apply_fixes(&text, edits)
                    && std::fs::write(path, &updated).is_ok()
                {
                    _ = fixed_files.fetch_add(1, Ordering::Relaxed);
                    _ = fixes_applied.fetch_add(count, Ordering::Relaxed);
                    text = updated;
                    found = find(&text);
                }
            }
            let tagged = found
                .into_iter()
                .map(|finding| (RULE.to_owned(), level, finding))
                .collect();
            engine::to_diagnostics(&rel, &text, tagged)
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
mod tests {
    use super::find;

    #[test]
    #[cfg(feature = "spell")]
    fn finds_and_fixes_typos() {
        let word = ["t", "eh"].concat();
        let found = find(&format!("let {word} = 1;\nfn calculate() {{}}\n"));
        assert_eq!(found.len(), 1, "one typo");
        let fix = found.first().and_then(|f| f.fix.as_ref());
        assert_eq!(fix.map(|f| f.replacement.as_str()), Some("the"), "fix");
    }
}
