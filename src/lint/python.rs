use std::path::Path;
use std::sync::LazyLock;

use ruff_db::diagnostic::Diagnostic;
use ruff_diagnostics::Applicability;
use ruff_linter::linter::{ParseSource, lint_fix, lint_only};
use ruff_linter::settings::LinterSettings;
use ruff_linter::settings::flags::Noqa;
use ruff_linter::settings::types::UnsafeFixes;
use ruff_linter::source_kind::SourceKind;
use ruff_python_ast::PySourceType;
use ruff_text_size::Ranged;

use super::Linted;
use crate::diagnostic::Finding;

static SETTINGS: LazyLock<LinterSettings> = LazyLock::new(|| LinterSettings::new(Path::new(".")));

pub(super) fn lint(path: &Path, text: &str, fix: bool) -> Linted {
    let source_type = PySourceType::from(path);
    let source = SourceKind::Python {
        code: text.to_owned(),
        is_stub: source_type.is_stub(),
    };
    if fix
        && let Ok(fixed) = lint_fix(
            path,
            None,
            Noqa::Enabled,
            UnsafeFixes::Disabled,
            &SETTINGS,
            &source,
            source_type,
        )
    {
        let fixes = fixed.fixed.counts().sum();
        let updated = fixed.transformed.source_code();
        let rewritten = (updated != text).then(|| updated.to_owned());
        return Linted {
            findings: convert(&fixed.result.diagnostics),
            rewritten,
            fixes,
        };
    }
    let result = lint_only(
        path,
        None,
        &SETTINGS,
        Noqa::Enabled,
        &source,
        source_type,
        ParseSource::None,
    );
    Linted {
        findings: convert(&result.diagnostics),
        rewritten: None,
        fixes: 0,
    }
}

fn convert(diagnostics: &[Diagnostic]) -> Vec<(String, Finding)> {
    diagnostics
        .iter()
        .map(|diagnostic| {
            let code = diagnostic
                .secondary_code()
                .map_or_else(|| "syntax".to_owned(), ToString::to_string);
            let (start, end) = diagnostic.range().map_or((0, 0), |range| {
                (range.start().to_usize(), range.end().to_usize())
            });
            let mut finding = Finding::new(start, end, diagnostic.concise_message().to_string());
            if let Some(fix) = diagnostic.fix()
                && fix.applicability() == Applicability::Safe
                && let [edit] = fix.edits()
            {
                finding.fix = Some(crate::diagnostic::Fix {
                    start: edit.start().to_usize(),
                    end: edit.end().to_usize(),
                    replacement: edit.content().unwrap_or("").to_owned(),
                });
            }
            (format!("ruff/{code}"), finding)
        })
        .collect()
}
