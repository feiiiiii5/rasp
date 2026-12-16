use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::Write;

use anyhow::Result;
use serde_json::json;

use crate::diagnostic::{Diagnostic, Severity};
use crate::engine::Outcome;
use crate::rules;
use crate::style::{Style, duration, plural, thousands, timing};

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub(crate) enum Format {
    Pretty,
    Compact,
    Json,
    Sarif,
    Github,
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
            github(out, outcome)?;
            pretty(out, outcome, Style { color: false })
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

fn pretty(out: &mut dyn Write, outcome: &Outcome, style: Style) -> Result<()> {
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
    summary(out, outcome, style)
}

pub(crate) fn summary(out: &mut dyn Write, outcome: &Outcome, style: Style) -> Result<()> {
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
        writeln!(out, "{} no problems", style.green("✓"))?;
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
    writeln!(
        out,
        "{} errors, {} warnings, {} files, {}",
        outcome.count(Severity::Error),
        outcome.count(Severity::Warn),
        thousands(outcome.files_checked),
        duration(outcome.duration)
    )?;
    Ok(())
}

fn json_report(out: &mut dyn Write, outcome: &Outcome, root: &str) -> Result<()> {
    let value = json!({
        "version": env!("CARGO_PKG_VERSION"),
        "root": root,
        "filesChecked": outcome.files_checked,
        "durationMs": outcome.duration.as_secs_f64() * 1000.0,
        "summary": {
            "errors": outcome.count(Severity::Error),
            "warnings": outcome.count(Severity::Warn),
            "fixable": outcome.diagnostics.iter().filter(|d| d.fixable).count(),
            "fixesApplied": outcome.fixes_applied,
        },
        "diagnostics": outcome.diagnostics,
    });
    serde_json::to_writer_pretty(&mut *out, &value)?;
    writeln!(out)?;
    Ok(())
}

fn sarif(out: &mut dyn Write, outcome: &Outcome) -> Result<()> {
    let mut rule_ids: Vec<&str> = outcome
        .diagnostics
        .iter()
        .map(|d| d.rule.as_str())
        .collect();
    rule_ids.sort_unstable();
    rule_ids.dedup();
    let rules_json: Vec<_> = rule_ids
        .iter()
        .map(|id| {
            let summary = rules::meta(id).map_or("Custom rule from rasp.toml", |m| m.summary);
            json!({ "id": id, "shortDescription": { "text": summary }, "helpUri": format!("https://rasp.pulkit.page/docs/rules#{id}") })
        })
        .collect();
    let results: Vec<_> = outcome
        .diagnostics
        .iter()
        .map(|d| {
            json!({
                "ruleId": d.rule,
                "level": if d.severity == Severity::Error { "error" } else { "warning" },
                "message": { "text": d.message },
                "locations": [{ "physicalLocation": {
                    "artifactLocation": { "uri": d.path },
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

pub(crate) fn github(out: &mut dyn Write, outcome: &Outcome) -> Result<()> {
    for d in &outcome.diagnostics {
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
    if let Some(path) = std::env::var_os("GITHUB_STEP_SUMMARY") {
        let mut table = String::from("### rasp\n\n");
        writeln!(
            table,
            "{} errors, {} warnings across {} files, checked {} files in {}\n",
            outcome.count(Severity::Error),
            outcome.count(Severity::Warn),
            outcome.files_with_problems(),
            thousands(outcome.files_checked),
            duration(outcome.duration)
        )?;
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
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(path)
        {
            file.write_all(table.as_bytes())?;
        }
    }
    Ok(())
}

pub(crate) fn fmt_report(
    out: &mut dyn Write,
    report: &crate::fmt::Report,
    check: bool,
    quiet: bool,
    style: Style,
) -> Result<()> {
    if !quiet {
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
    }
    let changed = report.changed.len();
    let failed = report.failed.len();
    let mark = if failed > 0 || (check && changed > 0) {
        style.red("✗")
    } else {
        style.green("✓")
    };
    let mut line = if check {
        format!("{mark} {} need formatting", plural(changed, "file"))
    } else {
        format!("{mark} formatted {}", plural(changed, "file"))
    };
    if failed > 0 {
        _ = write!(line, ", {} could not be parsed", plural(failed, "file"));
    }
    writeln!(out, "{line}")?;
    writeln!(
        out,
        "{} {}",
        style.dim(&format!("Scanned {} in", plural(report.files, "file"))),
        style.bold(&style.cyan(&duration(report.duration)))
    )?;
    Ok(())
}
