use std::fmt::Write as _;
use std::time::Duration;

use anyhow::{Result, bail};
use serde_json::json;

use super::graph::Graph;
use super::{Outcome, Status};
use crate::diagnostic::{Diagnostic, Severity};
use crate::output::{diagnostic_line, gitlab_value, sarif_value, xml_escape};
use crate::style::duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Junit,
    Sarif,
    Gitlab,
    Json,
    Markdown,
}

impl Kind {
    pub(crate) fn parse(text: &str) -> Result<Self> {
        Ok(match text {
            "junit" | "xml" => Self::Junit,
            "sarif" => Self::Sarif,
            "gitlab" | "codequality" | "code-quality" => Self::Gitlab,
            "json" => Self::Json,
            "markdown" | "md" | "summary" => Self::Markdown,
            other => {
                bail!("unknown report format `{other}`; use junit, sarif, gitlab, json or markdown")
            }
        })
    }
}

pub(crate) fn tail(log: &str, lines: usize) -> String {
    let all: Vec<&str> = log.trim_end().lines().collect();
    let start = all.len().saturating_sub(lines);
    all.get(start..).unwrap_or_default().join("\n")
}

fn diagnostics(outcomes: &[Outcome]) -> Vec<Diagnostic> {
    let mut all: Vec<Diagnostic> = outcomes
        .iter()
        .flat_map(|o| o.diagnostics.clone())
        .collect();
    all.sort();
    all
}

pub(crate) fn render(
    kind: Kind,
    graph: &Graph,
    outcomes: &[Outcome],
    elapsed: Duration,
) -> Result<String> {
    Ok(match kind {
        Kind::Junit => junit(graph, outcomes, elapsed),
        Kind::Sarif => format!(
            "{}\n",
            serde_json::to_string_pretty(&sarif_value(&diagnostics(outcomes)))?
        ),
        Kind::Gitlab => format!(
            "{}\n",
            serde_json::to_string_pretty(&gitlab_value(&diagnostics(outcomes)))?
        ),
        Kind::Json => format!(
            "{}\n",
            serde_json::to_string_pretty(&json_value(graph, outcomes, elapsed))?
        ),
        Kind::Markdown => markdown(graph, outcomes, elapsed),
    })
}

fn json_value(graph: &Graph, outcomes: &[Outcome], elapsed: Duration) -> serde_json::Value {
    json!({
        "version": env!("CARGO_PKG_VERSION"),
        "target": graph.name,
        "kind": graph.kind.label(),
        "durationMs": elapsed.as_secs_f64() * 1000.0,
        "passed": outcomes.iter().all(|o| o.status != Status::Failed),
        "tasks": outcomes.iter().map(|o| json!({
            "id": o.id,
            "command": o.command,
            "status": o.status.label(),
            "exitCode": o.code,
            "durationMs": o.duration.as_secs_f64() * 1000.0,
            "reason": o.reason,
            "log": o.log,
            "diagnostics": o.diagnostics,
            "failed": o.failed,
        })).collect::<Vec<_>>(),
    })
}

fn junit(graph: &Graph, outcomes: &[Outcome], elapsed: Duration) -> String {
    let count = |status: Status| outcomes.iter().filter(|o| o.status == status).count();
    let failures = count(Status::Failed);
    let skipped = count(Status::Skipped);
    let seconds = elapsed.as_secs_f64();
    let name = xml_escape(&format!("rasp {} {}", graph.kind.label(), graph.name));
    let mut xml = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    _ = writeln!(
        xml,
        r#"<testsuites name="{name}" tests="{}" failures="{failures}" errors="0" skipped="{skipped}" time="{seconds:.3}">"#,
        outcomes.len()
    );
    _ = writeln!(
        xml,
        r#"  <testsuite name="{name}" tests="{}" failures="{failures}" errors="0" skipped="{skipped}" time="{seconds:.3}">"#,
        outcomes.len()
    );
    for outcome in outcomes {
        _ = writeln!(
            xml,
            r#"    <testcase classname="{}" name="{}" time="{:.3}">"#,
            xml_escape(&graph.name),
            xml_escape(&outcome.id),
            outcome.duration.as_secs_f64()
        );
        let findings: Vec<String> = outcome.diagnostics.iter().map(diagnostic_line).collect();
        match outcome.status {
            Status::Failed => {
                let errors = outcome
                    .diagnostics
                    .iter()
                    .filter(|d| d.severity == Severity::Error)
                    .count();
                let message = match (errors, outcome.code) {
                    (0, Some(code)) => format!("`{}` exited with {code}", outcome.command),
                    (0, None) => format!("`{}` did not finish", outcome.command),
                    (n, _) => format!("{n} errors from `{}`", outcome.command),
                };
                let mut body = findings.join("\n");
                if !outcome.log.trim().is_empty() {
                    if !body.is_empty() {
                        body.push_str("\n\n");
                    }
                    body.push_str(&tail(&outcome.log, 200));
                }
                _ = writeln!(
                    xml,
                    r#"      <failure message="{}" type="rasp">{}</failure>"#,
                    xml_escape(&message),
                    xml_escape(&body)
                );
            }
            Status::Skipped => {
                _ = writeln!(
                    xml,
                    r#"      <skipped message="{}"/>"#,
                    xml_escape(outcome.reason.as_deref().unwrap_or("skipped"))
                );
            }
            Status::Passed | Status::Cached => {
                let mut body = findings.join("\n");
                if outcome.status == Status::Cached {
                    body.insert_str(0, "restored from the rasp cache\n");
                }
                if !outcome.log.trim().is_empty() {
                    body.push_str(&tail(&outcome.log, 200));
                }
                if !body.trim().is_empty() {
                    _ = writeln!(
                        xml,
                        "      <system-out>{}</system-out>",
                        xml_escape(body.trim_end())
                    );
                }
            }
        }
        xml.push_str("    </testcase>\n");
    }
    xml.push_str("  </testsuite>\n</testsuites>\n");
    xml
}

pub(crate) fn markdown(graph: &Graph, outcomes: &[Outcome], elapsed: Duration) -> String {
    let failed = outcomes
        .iter()
        .filter(|o| o.status == Status::Failed)
        .count();
    let mut text = format!(
        "### rasp {} `{}` {}\n\n",
        graph.kind.label(),
        graph.name,
        if failed > 0 { "failed" } else { "passed" }
    );
    _ = writeln!(
        text,
        "{} tasks in {}, {} failed\n",
        outcomes.len(),
        duration(elapsed),
        failed
    );
    text.push_str("| Task | Status | Time | Findings |\n| --- | --- | --- | --- |\n");
    for outcome in outcomes {
        let status = match outcome.status {
            Status::Passed => "passed",
            Status::Cached => "cached",
            Status::Failed => "**failed**",
            Status::Skipped => "skipped",
        };
        _ = writeln!(
            text,
            "| `{}` | {status} | {} | {} |",
            outcome.id.replace('|', "\\|"),
            if outcome.status == Status::Skipped {
                "-".to_owned()
            } else {
                duration(outcome.duration)
            },
            outcome.diagnostics.len()
        );
    }
    let mut findings: Vec<&Diagnostic> = outcomes.iter().flat_map(|o| &o.diagnostics).collect();
    findings.sort();
    if !findings.is_empty() {
        text.push_str("\n<details><summary>Findings</summary>\n\n```text\n");
        for d in findings.iter().take(200) {
            text.push_str(&diagnostic_line(d));
            text.push('\n');
        }
        text.push_str("```\n\n</details>\n");
    }
    text
}
