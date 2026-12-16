use std::path::Path;

use super::{Linted, Linter};

fn lint_text(rel: &str, text: &str, fix: bool) -> Option<Linted> {
    Linter::detect(rel).map(|linter| linter.lint(Path::new(rel), text, fix))
}

macro_rules! fixture {
    ($name:literal) => {
        include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/lint/",
            $name
        ))
    };
}

fn rules(rel: &str, text: &str) -> Vec<String> {
    lint_text(rel, text, false)
        .unwrap_or_else(|| panic!("no linter for {rel}"))
        .findings
        .into_iter()
        .map(|(rule, _)| rule)
        .collect()
}

#[test]
#[cfg(feature = "js")]
fn oxc_reports_correctness_rules() {
    let found = rules("debug.js", fixture!("debug.js"));
    assert!(
        found.contains(&"oxc/no-debugger".to_owned()),
        "debugger: {found:?}"
    );
    let found = rules("debug.ts", fixture!("debug.ts"));
    assert!(
        found.contains(&"oxc/no-unused-vars".to_owned()),
        "unused: {found:?}"
    );
}

#[test]
#[cfg(feature = "js")]
fn oxc_fix_removes_debugger() {
    let linted = lint_text("debug.js", fixture!("debug.js"), true).unwrap_or_else(|| panic!("js"));
    let fixed = linted.rewritten.unwrap_or_default();
    assert!(!fixed.contains("debugger"), "debugger removed: {fixed}");
}

#[test]
#[cfg(feature = "js")]
fn oxc_reports_syntax_errors() {
    assert_eq!(rules("bad.ts", "const = ;"), ["oxc/syntax"], "syntax");
}
