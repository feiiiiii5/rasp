use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, LazyLock};

use oxc_allocator::Allocator;
use oxc_diagnostics::OxcDiagnostic;
use oxc_linter::{
    ConfigStore, ConfigStoreBuilder, ContextSubHost, ContextSubHostOptions, ExternalPluginStore,
    FixKind, Fixer, LintOptions, Linter, Message, ModuleRecord, PossibleFixes,
};
use oxc_parser::{ParseOptions, Parser};
use oxc_semantic::SemanticBuilder;
use oxc_span::SourceType;

use super::Linted;
use crate::diagnostic::{Finding, Fix};

static LINTER: LazyLock<Option<Linter>> = LazyLock::new(|| {
    let mut store = ExternalPluginStore::default();
    let config = ConfigStoreBuilder::default().build(&mut store).ok()?;
    let store = ConfigStore::new(config, HashMap::default(), store);
    Some(Linter::new(LintOptions::default(), store, None).with_fix(FixKind::SafeFix))
});

pub(super) fn lint(path: &Path, text: &str, fix: bool) -> Linted {
    let Some(linter) = LINTER.as_ref() else {
        return Linted::default();
    };
    let messages = match run(linter, path, text) {
        Ok(messages) => messages,
        Err(errors) => {
            return Linted {
                findings: errors.iter().map(syntax).collect(),
                ..Linted::default()
            };
        }
    };
    if fix && messages.iter().any(|m| !m.fixes.is_empty()) {
        let before = messages.len();
        let source_type = SourceType::from_path(path).ok();
        let result = Fixer::new(text, messages.clone(), source_type).fix();
        if result.fixed {
            let updated = result.fixed_code.into_owned();
            let after = lint(path, &updated, false);
            return Linted {
                fixes: before.saturating_sub(after.findings.len()),
                findings: after.findings,
                rewritten: Some(updated),
            };
        }
    }
    Linted {
        findings: messages.iter().map(convert).collect(),
        ..Linted::default()
    }
}

fn run(linter: &Linter, path: &Path, text: &str) -> Result<Vec<Message>, Vec<OxcDiagnostic>> {
    let allocator = Allocator::default();
    let source_type = SourceType::from_path(path).unwrap_or_default();
    let parsed = Parser::new(&allocator, text, source_type)
        .with_options(ParseOptions {
            parse_regular_expression: true,
            allow_return_outside_function: true,
            ..ParseOptions::default()
        })
        .parse();
    if !parsed.diagnostics.is_empty() {
        return Err(parsed.diagnostics.into());
    }
    let program = allocator.alloc(parsed.program);
    let built = SemanticBuilder::new_linter().build(program);
    if !built.diagnostics.is_empty() {
        return Err(built.diagnostics.into());
    }
    let mut semantic = built.semantic;
    semantic.set_irregular_whitespaces(parsed.irregular_whitespaces);
    let record = Arc::new(ModuleRecord::new(path, &parsed.module_record, &semantic));
    let host = ContextSubHost::new(semantic, record, 0, ContextSubHostOptions::default());
    Ok(linter.run(path, vec![host], &allocator))
}

fn rule_id(error: &OxcDiagnostic) -> String {
    match (error.code.scope.as_deref(), error.code.number.as_deref()) {
        (Some("eslint") | None, Some(rule)) => format!("oxc/{rule}"),
        (Some(scope), Some(rule)) => {
            let plugin = scope.trim_start_matches("eslint-plugin-");
            format!("oxc/{plugin}/{rule}")
        }
        (_, None) => "oxc/syntax".to_owned(),
    }
}

fn syntax(error: &OxcDiagnostic) -> (String, Finding) {
    let (start, end) = error.labels.first().map_or((0, 0), |label| {
        let span = label.span();
        (span.start as usize, span.end as usize)
    });
    (
        "oxc/syntax".to_owned(),
        Finding::new(start, end, error.message.to_string()),
    )
}

fn convert(message: &Message) -> (String, Finding) {
    let mut finding = Finding::new(
        message.span.start as usize,
        message.span.end as usize,
        message.error.message.to_string(),
    );
    if let PossibleFixes::Single(fix) = &message.fixes
        && FixKind::SafeFix.can_apply(fix.kind)
    {
        finding.fix = Some(Fix {
            start: fix.span.start as usize,
            end: fix.span.end as usize,
            replacement: fix.content.to_string(),
        });
    }
    (rule_id(&message.error), finding)
}
