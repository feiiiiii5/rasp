use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::Write;

use anyhow::Result;
use serde::Serialize;
use serde_json::{Map, Value, json};

use super::engines::{EngineRun, Status};
use super::merge::Applied;
use super::pack::Category;
use super::score::{CategoryScore, Scored};
use crate::diagnostic::{Diagnostic, Severity};
use crate::style::Style;

pub(crate) const MARKER: &str = "<!-- rasp-doctor -->";
const PER_RULE: usize = 5;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Finding {
    pub(crate) rule: String,
    pub(crate) category: Category,
    pub(crate) severity: Severity,
    pub(crate) path: String,
    pub(crate) line: usize,
    pub(crate) column: usize,
    pub(crate) end_line: usize,
    pub(crate) end_column: usize,
    pub(crate) message: String,
    pub(crate) fingerprint: String,
    pub(crate) status: &'static str,
    pub(crate) fixable: bool,
    pub(crate) suggestion: Option<String>,
    pub(crate) docs: Option<String>,
    pub(crate) source: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) pack: Option<String>,
}

impl Finding {
    pub(crate) fn diagnostic(&self) -> Diagnostic {
        Diagnostic {
            rule: self.rule.clone(),
            severity: self.severity,
            path: self.path.clone(),
            line: self.line,
            column: self.column,
            end_line: self.end_line,
            end_column: self.end_column,
            message: self.message.clone(),
            source: self.source.clone(),
            fixable: false,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ProjectScore {
    pub(crate) path: String,
    pub(crate) score: u8,
    pub(crate) label: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) capped_by: Option<Category>,
    pub(crate) categories: BTreeMap<Category, CategoryScore>,
    pub(crate) kloc: f64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Summary {
    pub(crate) errors: usize,
    pub(crate) warnings: usize,
    pub(crate) new_errors: usize,
    pub(crate) new_warnings: usize,
    pub(crate) fixed: usize,
    pub(crate) files: usize,
    pub(crate) rules_off: Vec<String>,
    pub(crate) unsupported: Vec<String>,
    pub(crate) gate: Gate,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Gate {
    pub(crate) passed: bool,
    pub(crate) reasons: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PackRef {
    pub(crate) name: String,
    pub(crate) version: String,
    pub(crate) source: String,
}

impl From<&Applied> for PackRef {
    fn from(applied: &Applied) -> Self {
        Self {
            name: applied.name.clone(),
            version: applied.version.clone(),
            source: applied.source.clone(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BaseReport {
    #[serde(rename = "ref")]
    pub(crate) name: String,
    pub(crate) sha: String,
    pub(crate) score: u8,
    pub(crate) label: &'static str,
    pub(crate) delta: Option<i16>,
    pub(crate) categories: BTreeMap<Category, u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) note: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Report {
    pub(crate) schema_version: u32,
    pub(crate) score_version: u32,
    pub(crate) preset_version: String,
    pub(crate) root: String,
    pub(crate) name: String,
    pub(crate) scope: &'static str,
    pub(crate) base: Option<BaseReport>,
    pub(crate) packs: Vec<PackRef>,
    pub(crate) engines: Vec<EngineRun>,
    pub(crate) projects: Vec<ProjectScore>,
    pub(crate) score: u8,
    pub(crate) label: &'static str,
    pub(crate) partial: bool,
    pub(crate) findings: Vec<Finding>,
    pub(crate) fixed: Vec<Finding>,
    pub(crate) summary: Summary,
}

impl Report {
    pub(crate) fn partial_note(&self) -> Option<String> {
        let missing: Vec<&str> = self
            .engines
            .iter()
            .filter(|engine| engine.status == Status::Unavailable)
            .map(|engine| engine.name)
            .collect();
        (!missing.is_empty()).then(|| {
            format!(
                "partial score: {} unavailable on this platform, so its files were not checked",
                missing.join(" and ")
            )
        })
    }

    pub(crate) fn project(&self) -> Option<&ProjectScore> {
        self.projects.first()
    }

    fn name(&self) -> &str {
        &self.name
    }
}

pub(crate) fn scored_project(path: &str, scored: Scored, kloc: f64) -> ProjectScore {
    ProjectScore {
        path: path.to_owned(),
        score: scored.score,
        label: scored.label,
        capped_by: scored.capped_by,
        categories: scored.categories,
        kloc: (kloc * 100.0).round() / 100.0,
    }
}

pub(crate) fn json(out: &mut dyn Write, report: &Report) -> Result<()> {
    serde_json::to_writer_pretty(&mut *out, report)?;
    writeln!(out)?;
    Ok(())
}

pub(crate) const fn severity_word(severity: Severity) -> &'static str {
    match severity {
        Severity::Error => "error",
        Severity::Warn => "warning",
        Severity::Off => "note",
    }
}

pub(crate) fn sarif(out: &mut dyn Write, report: &Report) -> Result<()> {
    let mut rules: BTreeMap<&str, &Finding> = BTreeMap::new();
    for finding in &report.findings {
        _ = rules.entry(finding.rule.as_str()).or_insert(finding);
    }
    let index: BTreeMap<&str, usize> = rules
        .keys()
        .enumerate()
        .map(|(i, rule)| (*rule, i))
        .collect();
    let descriptors: Vec<Value> = rules
        .values()
        .map(|finding| {
            let mut properties = Map::new();
            drop(properties.insert("tags".to_owned(), json!([finding.category.id()])));
            if finding.category == Category::Security {
                let level = if finding.severity == Severity::Error {
                    "8.0"
                } else {
                    "5.0"
                };
                drop(properties.insert("security-severity".to_owned(), json!(level)));
            }
            let mut rule = Map::new();
            drop(rule.insert("id".to_owned(), json!(finding.rule)));
            drop(rule.insert("name".to_owned(), json!(finding.rule)));
            drop(rule.insert("properties".to_owned(), Value::Object(properties)));
            if let Some(docs) = &finding.docs {
                drop(rule.insert("helpUri".to_owned(), json!(docs)));
            }
            Value::Object(rule)
        })
        .collect();
    let results: Vec<Value> = report
        .findings
        .iter()
        .map(|finding| {
            json!({
                "ruleId": finding.rule,
                "ruleIndex": index.get(finding.rule.as_str()).copied().unwrap_or_default(),
                "level": severity_word(finding.severity),
                "message": { "text": finding.message },
                "locations": [{
                    "physicalLocation": {
                        "artifactLocation": { "uri": crate::output::uri(&finding.path), "uriBaseId": "%SRCROOT%" },
                        "region": {
                            "startLine": finding.line.max(1),
                            "startColumn": finding.column.max(1),
                            "endLine": finding.end_line.max(finding.line).max(1),
                            "endColumn": finding.end_column.max(1),
                        }
                    }
                }],
                "partialFingerprints": { "raspDoctor/v1": finding.fingerprint },
                "properties": { "category": finding.category.id() },
            })
        })
        .collect();
    let document = json!({
        "$schema": "https://json.schemastore.org/sarif-2.1.0.json",
        "version": "2.1.0",
        "runs": [{
            "tool": {
                "driver": {
                    "name": "rasp doctor",
                    "version": env!("CARGO_PKG_VERSION"),
                    "informationUri": "https://rasp.pulkit.page/docs/doctor/",
                    "rules": descriptors,
                }
            },
            "results": results,
            "properties": { "score": report.score, "label": report.label, "partial": report.partial, "scoreVersion": report.score_version },
        }]
    });
    serde_json::to_writer_pretty(&mut *out, &document)?;
    writeln!(out)?;
    Ok(())
}

pub(crate) fn counts(errors: usize, warnings: usize) -> String {
    match (errors, warnings) {
        (0, 0) => "clean".to_owned(),
        (e, 0) => crate::style::plural(e, "error"),
        (0, w) => crate::style::plural(w, "warning"),
        (e, w) => format!(
            "{}, {}",
            crate::style::plural(e, "error"),
            crate::style::plural(w, "warning")
        ),
    }
}

pub(crate) fn grouped(findings: &[Finding]) -> BTreeMap<Category, BTreeMap<&str, Vec<&Finding>>> {
    let mut groups: BTreeMap<Category, BTreeMap<&str, Vec<&Finding>>> = BTreeMap::new();
    for finding in findings {
        groups
            .entry(finding.category)
            .or_default()
            .entry(finding.path.as_str())
            .or_default()
            .push(finding);
    }
    groups
}

pub(crate) fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

pub(crate) fn markdown(out: &mut dyn Write, report: &Report) -> Result<()> {
    if let Some(base) = &report.base {
        out.write_all(
            super::comment::render(report, base, &super::comment::Links::default()).as_bytes(),
        )?;
        return Ok(());
    }
    writeln!(out, "{MARKER}")?;
    writeln!(out, "## rasp doctor: {}/100 {}", report.score, report.label)?;
    writeln!(out)?;
    if let Some(note) = report.partial_note() {
        writeln!(out, "**{}**", capitalized(&note))?;
        writeln!(out)?;
    }
    if let Some(project) = report.project() {
        writeln!(out, "| Category | Score | Findings |")?;
        writeln!(out, "| --- | ---: | --- |")?;
        for (category, score) in &project.categories {
            writeln!(
                out,
                "| {} | {} | {} |",
                category.title(),
                score.score,
                counts(score.errors, score.warnings)
            )?;
        }
        writeln!(out)?;
    }
    if let Some(project) = report.project()
        && let Some(category) = project.capped_by
    {
        writeln!(
            out,
            "The score is capped by {} errors.",
            category.title().to_lowercase()
        )?;
        writeln!(out)?;
    }
    if !report.findings.is_empty() {
        writeln!(
            out,
            "<details><summary>{}</summary>",
            counts(report.summary.errors, report.summary.warnings)
        )?;
        writeln!(out)?;
        for (category, files) in grouped(&report.findings) {
            writeln!(out, "### {}", category.title())?;
            writeln!(out)?;
            for (path, findings) in files {
                for finding in findings {
                    writeln!(
                        out,
                        "- `{path}:{}` **{}** `{}`: {}",
                        finding.line,
                        severity_word(finding.severity),
                        finding.rule,
                        finding.message.replace('\n', " ")
                    )?;
                }
            }
            writeln!(out)?;
        }
        writeln!(out, "</details>")?;
        writeln!(out)?;
    }
    let packs: Vec<String> = report
        .packs
        .iter()
        .map(|p| format!("{} {}", p.name, p.version))
        .collect();
    writeln!(
        out,
        "Packs: {}. Score version {}.",
        packs.join(", "),
        report.score_version
    )?;
    Ok(())
}

fn bar(style: Style, score: u8) -> String {
    let filled = usize::from(score.div_euclid(10));
    let text = format!("{}{}", "■".repeat(filled), "·".repeat(10 - filled));
    match score {
        90.. => style.green(&text),
        75..=89 => style.cyan(&text),
        50..=74 => style.yellow(&text),
        _ => style.red(&text),
    }
}

fn painted_score(style: Style, score: u8, label: &str) -> String {
    let text = format!("{score}/100 {label}");
    match score {
        90.. => style.green(&text),
        75..=89 => style.cyan(&text),
        50..=74 => style.yellow(&text),
        _ => style.red(&text),
    }
}

pub(crate) fn pretty(out: &mut dyn Write, report: &Report, verbose: bool) -> Result<()> {
    let style = Style::stdout();
    writeln!(
        out,
        "{}  {}  {}",
        style.bold("rasp doctor"),
        report.name(),
        style.bold(&painted_score(style, report.score, report.label))
    )?;
    if let Some(base) = &report.base {
        writeln!(out, "{}", style.dim(&compared(report, base)))?;
    }
    if let Some(note) = report.partial_note() {
        writeln!(out, "{}", style.yellow(&note))?;
    }
    if let Some(project) = report.project() {
        writeln!(out)?;
        for (category, score) in &project.categories {
            writeln!(
                out,
                "  {:<18} {:>3}  {}  {}",
                category.title(),
                score.score,
                bar(style, score.score),
                style.dim(&counts(score.errors, score.warnings))
            )?;
        }
        if let Some(category) = project.capped_by {
            writeln!(
                out,
                "\n  {}",
                style.yellow(&format!(
                    "capped by {} errors",
                    category.title().to_lowercase()
                ))
            )?;
        }
    }
    for (category, files) in grouped(&report.findings) {
        writeln!(out, "\n{}", style.bold(category.title()))?;
        let mut shown: BTreeMap<&str, usize> = BTreeMap::new();
        let mut hidden: BTreeMap<&str, usize> = BTreeMap::new();
        for (path, findings) in files {
            let visible: Vec<&&Finding> = findings
                .iter()
                .filter(|finding| {
                    let count = shown.entry(finding.rule.as_str()).or_insert(0);
                    *count += 1;
                    let keep = verbose || *count <= PER_RULE;
                    if !keep {
                        *hidden.entry(finding.rule.as_str()).or_insert(0) += 1;
                    }
                    keep
                })
                .collect();
            if visible.is_empty() {
                continue;
            }
            writeln!(out, "  {}", style.underline(path))?;
            for finding in visible {
                let severity = match finding.severity {
                    Severity::Error => style.red("error"),
                    _ => style.yellow("warn "),
                };
                let new = if report.base.is_some() && finding.status == "new" {
                    format!("  {}", style.bold("new"))
                } else {
                    String::new()
                };
                writeln!(
                    out,
                    "    {:>4}:{:<3} {severity}  {}  {}{new}",
                    finding.line,
                    finding.column,
                    finding.message.lines().next().unwrap_or_default(),
                    style.dim(&finding.rule)
                )?;
            }
        }
        for (rule, count) in hidden {
            writeln!(
                out,
                "  {}",
                style.dim(&format!("{count} more from {rule} (--verbose shows all)"))
            )?;
        }
    }
    writeln!(out)?;
    footer(out, report, style)
}

fn compared(report: &Report, base: &BaseReport) -> String {
    let summary = &report.summary;
    let mut text = format!("{}: ", super::comment::delta(base));
    text.push_str(&super::comment::new_counts(
        summary.new_errors,
        summary.new_warnings,
    ));
    if summary.fixed > 0 {
        _ = write!(
            text,
            ", {} fixed",
            crate::style::plural(summary.fixed, "finding")
        );
    }
    if let Some(note) = &base.note {
        _ = write!(text, "; {note}");
    }
    text
}

fn footer(out: &mut dyn Write, report: &Report, style: Style) -> Result<()> {
    let packs: Vec<String> = report
        .packs
        .iter()
        .map(|p| format!("{} {} ({})", p.name, p.version, p.source))
        .collect();
    writeln!(out, "{} {}", style.dim("packs"), packs.join(", "))?;
    let engines: Vec<String> = report
        .engines
        .iter()
        .map(|engine| match (engine.status, &engine.reason) {
            (Status::Ran, _) => engine.name.to_owned(),
            (Status::Unavailable, _) => format!("{} unavailable on this platform", engine.name),
            (Status::Failed, _) => format!("{} failed", engine.name),
            (Status::Skipped, Some(reason)) => format!("{} skipped ({reason})", engine.name),
            (Status::Skipped, None) => format!("{} skipped", engine.name),
        })
        .collect();
    writeln!(out, "{} {}", style.dim("engines"), engines.join(", "))?;
    if !report.summary.rules_off.is_empty() {
        writeln!(
            out,
            "{} {}",
            style.dim("turned off in rasp.toml"),
            report.summary.rules_off.join(", ")
        )?;
    }
    for note in &report.summary.unsupported {
        writeln!(out, "{} {note}", style.dim("note"))?;
    }
    writeln!(
        out,
        "{} in {}",
        counts(report.summary.errors, report.summary.warnings),
        crate::style::plural(report.summary.files, "file")
    )?;
    if !report.summary.gate.passed {
        writeln!(
            out,
            "{}",
            style.red(&format!(
                "gate failed: {}",
                report.summary.gate.reasons.join("; ")
            ))
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn partial_report() -> Report {
        Report {
            schema_version: 1,
            score_version: 1,
            preset_version: "rasp/strict@1.0.0 rasp/swift@1.0.0".to_owned(),
            root: "/work/app".to_owned(),
            name: "app".to_owned(),
            scope: "full",
            base: None,
            packs: Vec::new(),
            engines: vec![EngineRun::unavailable("swiftlint")],
            projects: Vec::new(),
            score: 100,
            label: "Great",
            partial: true,
            findings: Vec::new(),
            fixed: Vec::new(),
            summary: Summary {
                errors: 0,
                warnings: 0,
                new_errors: 0,
                new_warnings: 0,
                fixed: 0,
                files: 1,
                rules_off: Vec::new(),
                unsupported: Vec::new(),
                gate: Gate {
                    passed: true,
                    reasons: Vec::new(),
                },
            },
        }
    }

    fn render(write: fn(&mut dyn Write, &Report) -> Result<()>) -> String {
        let mut out = Vec::new();
        write(&mut out, &partial_report()).unwrap();
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn an_unavailable_engine_marks_the_score_partial_in_every_format() {
        let pretty = render(|out, report| pretty(out, report, false));
        assert!(pretty.contains("partial score: swiftlint unavailable on this platform, so its files were not checked"), "{pretty}");
        assert!(
            pretty.contains("engines swiftlint unavailable on this platform"),
            "{pretty}"
        );
        let markdown = render(markdown);
        assert!(
            markdown.contains("**Partial score: swiftlint unavailable on this platform"),
            "{markdown}"
        );
        let json: Value = serde_json::from_str(&render(json)).unwrap();
        assert_eq!(json["partial"], true);
        assert_eq!(json["engines"][0]["status"], "unavailable");
        assert!(
            json["engines"][0]["reason"]
                .as_str()
                .unwrap()
                .starts_with("unavailable on this platform: no swiftlint build for ")
        );
        let sarif: Value = serde_json::from_str(&render(sarif)).unwrap();
        assert_eq!(sarif["runs"][0]["properties"]["partial"], true);
    }
}
