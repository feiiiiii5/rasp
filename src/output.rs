use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::Write;
use std::path::Path;

use anyhow::Result;
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use serde::Serialize;
use serde_json::json;

use crate::diagnostic::{Diagnostic, Severity};
use crate::engine::{Outcome, ToolFailure};
use crate::rules;
use crate::style::{Style, duration, plural, timing};

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub(crate) enum Format {
    Pretty,
    Compact,
    Json,
    Sarif,
    Github,
    Junit,
    Gitlab,
}

pub(crate) fn render(
    out: &mut dyn Write,
    format: Format,
    outcome: &Outcome,
    root: &str,
) -> Result<()> {
    match format {
        Format::Pretty => pretty(out, outcome, Style::stdout()),
        Format::Compact => compact(out, outcome),
        Format::Json => json_report(out, outcome, root),
        Format::Sarif => sarif(out, outcome),
        Format::Github => {
            github(out, outcome, root)?;
            pretty(out, outcome, Style { color: false })
        }
        Format::Junit => junit(out, outcome),
        Format::Gitlab => gitlab(out, &outcome.diagnostics),
    }
}

pub(crate) fn render_quiet(
    out: &mut dyn Write,
    format: Format,
    outcome: &Outcome,
    root: &str,
) -> Result<()> {
    match format {
        Format::Pretty | Format::Compact => counts(out, outcome, Style::stdout()),
        Format::Github => {
            github(out, outcome, root)?;
            counts(out, outcome, Style { color: false })
        }
        Format::Json | Format::Sarif | Format::Junit | Format::Gitlab => {
            render(out, format, outcome, root)
        }
    }
}

fn severity_word(style: Style, severity: Severity) -> String {
    match severity {
        Severity::Error => style.red("error"),
        Severity::Warn => style.yellow("warn "),
        Severity::Off => style.dim("off  "),
    }
}

pub(crate) fn pretty(out: &mut dyn Write, outcome: &Outcome, style: Style) -> Result<()> {
    findings(out, outcome, style)?;
    summary(out, outcome, style)
}

pub(crate) fn findings(out: &mut dyn Write, outcome: &Outcome, style: Style) -> Result<()> {
    let mut by_file: BTreeMap<&str, Vec<&Diagnostic>> = BTreeMap::new();
    for diagnostic in &outcome.diagnostics {
        by_file
            .entry(diagnostic.path.as_str())
            .or_default()
            .push(diagnostic);
    }
    for (path, diagnostics) in &by_file {
        writeln!(out, "{}", style.underline(&style.bold(path)))?;
        for d in diagnostics {
            let position = format!("{}:{}", d.line, d.column);
            let fix = if d.fixable {
                style.dim(" (fixable)")
            } else {
                String::new()
            };
            writeln!(
                out,
                "  {:>8}  {}  {}{}  {}",
                style.dim(&position),
                severity_word(style, d.severity),
                d.message,
                fix,
                style.dim(&d.rule)
            )?;
            if let Some(source) = d.source.as_deref().filter(|s| !s.trim().is_empty()) {
                let trimmed = source.trim_start();
                let indent = source.chars().count() - trimmed.chars().count();
                let shown: String = trimmed.chars().take(100).collect();
                writeln!(out, "  {:>8}  {}", style.dim("│"), style.dim(&shown))?;
                let caret_at = d.column.saturating_sub(1).saturating_sub(indent);
                let width = if d.end_line == d.line {
                    d.end_column.saturating_sub(d.column).clamp(1, 60)
                } else {
                    1
                };
                if caret_at < 100 {
                    writeln!(
                        out,
                        "  {:>8}  {}{}",
                        style.dim("│"),
                        " ".repeat(caret_at),
                        style.red(&"^".repeat(width))
                    )?;
                }
            }
        }
        writeln!(out)?;
    }
    Ok(())
}

pub(crate) fn summary(out: &mut dyn Write, outcome: &Outcome, style: Style) -> Result<()> {
    counts(out, outcome, style)?;
    writeln!(
        out,
        "{}",
        timing(
            style,
            &format!("Checked {}", plural(outcome.files_checked, "file")),
            outcome.duration
        )
    )?;
    Ok(())
}

pub(crate) fn counts(out: &mut dyn Write, outcome: &Outcome, style: Style) -> Result<()> {
    let errors = outcome.count(Severity::Error);
    let warnings = outcome.count(Severity::Warn);
    let fixable = outcome.diagnostics.iter().filter(|d| d.fixable).count();
    if outcome.fixes_applied > 0 {
        writeln!(
            out,
            "{} fixed {} in {}",
            style.green("✓"),
            plural(outcome.fixes_applied, "problem"),
            plural(outcome.files_fixed, "file")
        )?;
    }
    if errors + warnings == 0 {
        if outcome.failed.is_empty() {
            writeln!(out, "{} no problems", style.green("✓"))?;
        }
    } else {
        let mark = if errors > 0 {
            style.red("✗")
        } else {
            style.yellow("!")
        };
        let mut line = format!(
            "{mark} {} and {} in {}",
            plural(errors, "error"),
            plural(warnings, "warning"),
            plural(outcome.files_with_problems(), "file")
        );
        if fixable > 0 {
            line.push_str(&style.dim(&format!(" · {fixable} fixable with --fix")));
        }
        writeln!(out, "{line}")?;
    }
    if !outcome.failed.is_empty() {
        writeln!(
            out,
            "{} incomplete: {}",
            style.red("✗"),
            crate::engine::describe(&outcome.failed)
        )?;
    }
    Ok(())
}

fn compact(out: &mut dyn Write, outcome: &Outcome) -> Result<()> {
    for d in &outcome.diagnostics {
        writeln!(
            out,
            "{}:{}:{}: {} [{}] {}",
            d.path,
            d.line,
            d.column,
            d.severity.label(),
            d.rule,
            d.message
        )?;
    }
    let mut line = format!(
        "{}, {}, {}, {}",
        plural(outcome.count(Severity::Error), "error"),
        plural(outcome.count(Severity::Warn), "warning"),
        plural(outcome.files_checked, "file"),
        duration(outcome.duration)
    );
    if !outcome.failed.is_empty() {
        _ = write!(
            line,
            ", incomplete: {}",
            crate::engine::describe(&outcome.failed)
        );
    }
    writeln!(out, "{line}")?;
    Ok(())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct JsonReport<'a> {
    version: &'a str,
    root: String,
    files_checked: usize,
    duration_ms: f64,
    summary: serde_json::Value,
    failed: &'a [ToolFailure],
    diagnostics: &'a [Diagnostic],
}

fn json_report(out: &mut dyn Write, outcome: &Outcome, root: &str) -> Result<()> {
    let report = JsonReport {
        version: env!("CARGO_PKG_VERSION"),
        root: crate::slash::path(Path::new(root)),
        files_checked: outcome.files_checked,
        duration_ms: outcome.duration.as_secs_f64() * 1000.0,
        summary: json!({
            "errors": outcome.count(Severity::Error),
            "warnings": outcome.count(Severity::Warn),
            "fixable": outcome.diagnostics.iter().filter(|d| d.fixable).count(),
            "fixesApplied": outcome.fixes_applied,
            "complete": outcome.failed.is_empty(),
        }),
        failed: &outcome.failed,
        diagnostics: &outcome.diagnostics,
    };
    serde_json::to_writer_pretty(&mut *out, &report)?;
    writeln!(out)?;
    Ok(())
}

const URI_KEPT: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~')
    .remove(b'/');

pub(crate) fn uri(path: &str) -> String {
    let encoded = utf8_percent_encode(path, URI_KEPT);
    if path.starts_with('/') {
        format!("file://{encoded}")
    } else if Path::new(path).is_absolute() {
        format!("file:///{encoded}")
    } else {
        encoded.to_string()
    }
}

fn sarif_rule(id: &str) -> serde_json::Value {
    let summary = rules::meta(id)
        .map(|meta| meta.summary)
        .or_else(|| crate::i18n::rule_summary(id));
    match summary {
        Some(summary) => json!({
            "id": id,
            "shortDescription": { "text": summary },
            "helpUri": format!("https://rasp.pulkit.page/docs/rules#{id}"),
        }),
        None if id.starts_with("custom/") => json!({
            "id": id,
            "shortDescription": { "text": "Custom rule from rasp.toml" },
        }),
        None => json!({ "id": id, "shortDescription": { "text": id } }),
    }
}

fn sarif(out: &mut dyn Write, outcome: &Outcome) -> Result<()> {
    let mut rule_ids: Vec<&str> = outcome
        .diagnostics
        .iter()
        .map(|d| d.rule.as_str())
        .collect();
    rule_ids.sort_unstable();
    rule_ids.dedup();
    let rules_json: Vec<_> = rule_ids.iter().map(|id| sarif_rule(id)).collect();
    let results: Vec<_> = outcome
        .diagnostics
        .iter()
        .map(|d| {
            json!({
                "ruleId": d.rule,
                "level": if d.severity == Severity::Error { "error" } else { "warning" },
                "message": { "text": d.message },
                "locations": [{ "physicalLocation": {
                    "artifactLocation": { "uri": uri(&d.path) },
                    "region": { "startLine": d.line, "startColumn": d.column, "endLine": d.end_line, "endColumn": d.end_column.max(d.column + usize::from(d.end_line == d.line && d.end_column <= d.column)) }
                }}]
            })
        })
        .collect();
    let value = json!({
        "$schema": "https://json.schemastore.org/sarif-2.1.0.json",
        "version": "2.1.0",
        "runs": [{
            "tool": { "driver": { "name": "rasp", "version": env!("CARGO_PKG_VERSION"), "informationUri": "https://rasp.pulkit.page", "rules": rules_json } },
            "invocations": [{
                "executionSuccessful": outcome.failed.is_empty(),
                "toolExecutionNotifications": outcome.failed.iter().map(|failure| json!({
                    "level": "error",
                    "message": { "text": failure.message },
                    "properties": { "tool": failure.tool, "problem": failure.problem },
                })).collect::<Vec<_>>(),
            }],
            "results": results
        }]
    });
    serde_json::to_writer_pretty(&mut *out, &value)?;
    writeln!(out)?;
    Ok(())
}

fn escape_data(text: &str) -> String {
    text.replace('%', "%25")
        .replace('\r', "%0D")
        .replace('\n', "%0A")
}

fn escape_property(text: &str) -> String {
    escape_data(text).replace(':', "%3A").replace(',', "%2C")
}

pub(crate) fn annotations(out: &mut dyn Write, diagnostics: &[Diagnostic]) -> Result<()> {
    for d in diagnostics {
        let kind = if d.severity == Severity::Error {
            "error"
        } else {
            "warning"
        };
        writeln!(
            out,
            "::{kind} file={},line={},col={},endLine={},endColumn={},title={}::{}",
            escape_property(&d.path),
            d.line,
            d.column,
            d.end_line,
            d.end_column,
            escape_property(&format!("rasp {}", d.rule)),
            escape_data(&d.message)
        )?;
    }
    Ok(())
}

pub(crate) fn annotation(
    out: &mut dyn Write,
    kind: &str,
    title: &str,
    message: &str,
) -> Result<()> {
    writeln!(
        out,
        "::{kind} title={}::{}",
        escape_property(title),
        escape_data(message)
    )?;
    Ok(())
}

pub(crate) fn append_step_summary(markdown: &str) -> Result<()> {
    if let Some(path) = std::env::var_os("GITHUB_STEP_SUMMARY") {
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(path)?;
        file.write_all(markdown.as_bytes())?;
    }
    Ok(())
}

pub(crate) fn github(out: &mut dyn Write, outcome: &Outcome, root: &str) -> Result<()> {
    let summary = github_summary(outcome)?;
    crate::github::annotate(
        out,
        &crate::github::command_name(),
        &outcome.diagnostics,
        Path::new(root),
        &summary,
        !outcome.failed.is_empty(),
    )?;
    for failure in &outcome.failed {
        annotation(
            out,
            "error",
            &format!(
                "rasp {}",
                crate::engine::describe(std::slice::from_ref(failure))
            ),
            &failure.message,
        )?;
    }
    append_step_summary(&summary)
}

fn github_summary(outcome: &Outcome) -> Result<String> {
    let mut table = String::from("### rasp\n\n");
    writeln!(
        table,
        "{}, {} across {}, checked {} in {}\n",
        plural(outcome.count(Severity::Error), "error"),
        plural(outcome.count(Severity::Warn), "warning"),
        plural(outcome.files_with_problems(), "file"),
        plural(outcome.files_checked, "file"),
        duration(outcome.duration)
    )?;
    if !outcome.failed.is_empty() {
        writeln!(
            table,
            "Incomplete: {}\n",
            crate::engine::describe(&outcome.failed)
        )?;
    }
    let mut per_rule: BTreeMap<&str, usize> = BTreeMap::new();
    for d in &outcome.diagnostics {
        *per_rule.entry(d.rule.as_str()).or_default() += 1;
    }
    if !per_rule.is_empty() {
        table.push_str("| Rule | Findings |\n| --- | --- |\n");
        for (rule, count) in per_rule {
            writeln!(table, "| `{rule}` | {count} |")?;
        }
    }
    Ok(table)
}

pub(crate) fn xml_escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&apos;"),
            '\t' | '\n' | '\r' => escaped.push(c),
            c if c.is_control() => {}
            c => escaped.push(c),
        }
    }
    escaped
}

pub(crate) fn diagnostic_line(d: &Diagnostic) -> String {
    format!(
        "{}:{}:{}: {} [{}] {}",
        d.path,
        d.line,
        d.column,
        d.severity.label(),
        d.rule,
        d.message
    )
}

fn junit(out: &mut dyn Write, outcome: &Outcome) -> Result<()> {
    let mut by_file: BTreeMap<&str, Vec<&Diagnostic>> = BTreeMap::new();
    for d in &outcome.diagnostics {
        by_file.entry(d.path.as_str()).or_default().push(d);
    }
    let seconds = outcome.duration.as_secs_f64();
    let failures = by_file
        .values()
        .filter(|ds| ds.iter().any(|d| d.severity == Severity::Error))
        .count();
    let errors = outcome.failed.len();
    let tests = (by_file.len() + errors).max(1);
    writeln!(out, r#"<?xml version="1.0" encoding="UTF-8"?>"#)?;
    writeln!(
        out,
        r#"<testsuites name="rasp" tests="{tests}" failures="{failures}" errors="{errors}" time="{seconds:.3}">"#
    )?;
    writeln!(
        out,
        r#"  <testsuite name="rasp" tests="{tests}" failures="{failures}" errors="{errors}" skipped="0" time="{seconds:.3}">"#
    )?;
    for failure in &outcome.failed {
        let tool = xml_escape(&failure.tool);
        writeln!(out, r#"    <testcase classname="rasp" name="{tool}">"#)?;
        writeln!(
            out,
            r#"      <error message="{}" type="rasp">{}</error>"#,
            xml_escape(&crate::engine::describe(std::slice::from_ref(failure))),
            xml_escape(&failure.message)
        )?;
        writeln!(out, "    </testcase>")?;
    }
    if by_file.is_empty() && errors == 0 {
        writeln!(
            out,
            r#"    <testcase classname="rasp" name="{} files checked" time="{seconds:.3}"/>"#,
            outcome.files_checked
        )?;
    }
    for (path, diagnostics) in &by_file {
        let path = xml_escape(path);
        let errors = diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .count();
        let body: Vec<String> = diagnostics.iter().map(|d| diagnostic_line(d)).collect();
        writeln!(
            out,
            r#"    <testcase classname="rasp" name="{path}" file="{path}">"#
        )?;
        if errors > 0 {
            writeln!(
                out,
                r#"      <failure message="{}" type="rasp">{}</failure>"#,
                xml_escape(&format!("{} in {path}", plural(errors, "error"))),
                xml_escape(&body.join("\n"))
            )?;
        } else {
            writeln!(
                out,
                "      <system-out>{}</system-out>",
                xml_escape(&body.join("\n"))
            )?;
        }
        writeln!(out, "    </testcase>")?;
    }
    writeln!(out, "  </testsuite>")?;
    writeln!(out, "</testsuites>")?;
    Ok(())
}

pub(crate) fn fingerprint(d: &Diagnostic) -> String {
    use sha2::Digest as _;
    let mut hasher = sha2::Sha256::new();
    for part in [
        d.rule.as_str(),
        d.path.as_str(),
        &d.line.to_string(),
        &d.column.to_string(),
        d.message.as_str(),
    ] {
        hasher.update(part.as_bytes());
        hasher.update([0]);
    }
    hex(&hasher.finalize())
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        _ = write!(text, "{byte:02x}");
    }
    text
}

pub(crate) fn gitlab_value(diagnostics: &[Diagnostic]) -> serde_json::Value {
    serde_json::Value::Array(
        diagnostics
            .iter()
            .map(|d| {
                json!({
                    "description": format!("{}: {}", d.rule, d.message),
                    "check_name": d.rule,
                    "fingerprint": fingerprint(d),
                    "severity": if d.severity == Severity::Error { "major" } else { "minor" },
                    "location": {
                        "path": d.path,
                        "lines": { "begin": d.line, "end": d.end_line.max(d.line) },
                    },
                })
            })
            .collect(),
    )
}

fn gitlab(out: &mut dyn Write, diagnostics: &[Diagnostic]) -> Result<()> {
    serde_json::to_writer_pretty(&mut *out, &gitlab_value(diagnostics))?;
    writeln!(out)?;
    Ok(())
}

pub(crate) fn sarif_value(diagnostics: &[Diagnostic]) -> serde_json::Value {
    let mut buffer = Vec::new();
    let outcome = Outcome {
        diagnostics: diagnostics.to_vec(),
        ..Outcome::default()
    };
    if sarif(&mut buffer, &outcome).is_err() {
        return serde_json::Value::Null;
    }
    serde_json::from_slice(&buffer).unwrap_or(serde_json::Value::Null)
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Others {
    pub(crate) changed: usize,
    pub(crate) failed: usize,
    pub(crate) files: usize,
    pub(crate) duration: std::time::Duration,
}

pub(crate) fn fmt_report(
    out: &mut dyn Write,
    report: &crate::fmt::Report,
    others: Others,
    check: bool,
    style: Style,
) -> Result<()> {
    for changed in &report.changed {
        let verb = if check { "would reformat" } else { "formatted" };
        writeln!(
            out,
            "{} {}  {} {}",
            style.dim(verb),
            style.bold(&changed.path),
            style.green(&format!("+{}", changed.added)),
            style.red(&format!("-{}", changed.removed))
        )?;
    }
    for failed in &report.failed {
        writeln!(
            out,
            "{} {}  {}",
            style.red("failed"),
            style.bold(&failed.path),
            style.dim(&failed.message)
        )?;
    }
    let changed = report.changed.len() + others.changed;
    let failed = report.failed.len() + others.failed;
    let mark = if failed > 0 || (check && changed > 0) {
        style.red("✗")
    } else {
        style.green("✓")
    };
    let mut line = if check {
        let verb = if changed == 1 { "needs" } else { "need" };
        format!("{mark} {} {verb} formatting", plural(changed, "file"))
    } else {
        format!("{mark} formatted {}", plural(changed, "file"))
    };
    if failed > 0 {
        _ = write!(line, ", {} could not be formatted", plural(failed, "file"));
    }
    let mut missing: Vec<&str> = report.failed.iter().filter_map(|f| f.missing).collect();
    missing.sort_unstable();
    missing.dedup();
    if let Some((last, rest)) = missing.split_last() {
        let names = if rest.is_empty() {
            (*last).to_owned()
        } else {
            format!("{} and {last}", rest.join(", "))
        };
        _ = write!(line, " because {names} could not be installed");
    }
    writeln!(out, "{line}")?;
    writeln!(
        out,
        "{} {}",
        style.dim(&format!(
            "Scanned {} in",
            plural(report.files + others.files, "file")
        )),
        style.bold(&style.cyan(&duration(report.duration + others.duration)))
    )?;
    Ok(())
}
