mod audit;
mod commands;
pub(crate) mod context;
pub(crate) mod hook;
mod mcp;
pub(crate) mod mcp_server;
mod parts;
pub(crate) mod setup;

use std::collections::HashSet;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use anyhow::Result;

use crate::cli::{git_files, git_toplevel};
use crate::config::Config;
use crate::diagnostic::{Diagnostic, Severity};
use crate::engine::{self, Outcome, Request};

pub(crate) const REPORT_BUDGET: usize = 2000;
pub(crate) const REPORT_LINES: usize = 10;

pub(crate) fn changed_files(root: &Path) -> Result<HashSet<PathBuf>> {
    let top = git_toplevel(root)?;
    let mut files = git_files(
        &top,
        &["diff", "--name-only", "--diff-filter=d", "HEAD", "--"],
    )
    .or_else(|_| git_files(&top, &["diff", "--name-only", "--diff-filter=d"]))?;
    files.extend(git_files(
        &top,
        &["ls-files", "--others", "--exclude-standard"],
    )?);
    Ok(files
        .into_iter()
        .filter_map(|p| p.canonicalize().ok())
        .collect())
}

pub(crate) fn check(
    root: &Path,
    config: &Config,
    paths: Vec<PathBuf>,
    only: Option<HashSet<PathBuf>>,
    fix: bool,
) -> Result<Outcome> {
    let request = Request {
        root,
        config,
        paths,
        only,
        fix,
        rule_filter: Vec::new(),
    };
    engine::run(&request, &|_| {})
}

pub(crate) fn errors(outcome: &Outcome) -> Vec<&Diagnostic> {
    outcome
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .collect()
}

pub(crate) fn report(findings: &[&Diagnostic]) -> String {
    let mut text = String::new();
    let mut shown = 0;
    for diagnostic in findings.iter().take(REPORT_LINES) {
        let message: String = diagnostic.message.chars().take(160).collect();
        let line = format!(
            "{}:{}:{} {} {}\n",
            diagnostic.path, diagnostic.line, diagnostic.column, diagnostic.rule, message
        );
        if text.len() + line.len() > REPORT_BUDGET - 40 {
            break;
        }
        text.push_str(&line);
        shown += 1;
    }
    let rest = findings.len() - shown;
    if rest > 0 {
        _ = writeln!(text, "+{rest} more");
    }
    text
}

#[cfg(test)]
mod tests {
    use super::{REPORT_BUDGET, report};
    use crate::diagnostic::{Diagnostic, Severity};

    fn finding(n: usize, message: &str) -> Diagnostic {
        Diagnostic {
            rule: "no-em-dash".to_owned(),
            severity: Severity::Error,
            path: format!("src/file{n}.rs"),
            line: n,
            column: 3,
            end_line: n,
            end_column: 4,
            message: message.to_owned(),
            source: None,
            fixable: false,
        }
    }

    #[test]
    fn report_lists_first_ten_then_counts_the_rest() {
        let all: Vec<_> = (1..=14).map(|n| finding(n, "bad dash")).collect();
        let refs: Vec<_> = all.iter().collect();
        let text = report(&refs);
        assert!(
            text.starts_with("src/file1.rs:1:3 no-em-dash bad dash\n"),
            "{text}"
        );
        assert_eq!(text.lines().count(), 11, "{text}");
        assert!(text.ends_with("+4 more\n"), "{text}");
    }

    #[test]
    fn report_stays_under_budget() {
        let long = "x".repeat(5000);
        let all: Vec<_> = (1..=40).map(|n| finding(n, &long)).collect();
        let refs: Vec<_> = all.iter().collect();
        let text = report(&refs);
        assert!(text.len() < REPORT_BUDGET, "{}", text.len());
        assert!(text.ends_with("+30 more\n"), "{text}");
    }
}
