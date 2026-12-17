use std::fmt::Write as _;
use std::io::Write;

use anyhow::Result;
use serde::Serialize;

use super::budget::{Finding, TargetResult, format_metric, format_score, metric_label};
use super::config::{CATEGORIES, METRICS};
use super::static_audit::{human_bytes, rule_description};
use crate::diagnostic::{Diagnostic, Severity};
use crate::style::Style;

#[derive(Debug, Clone, Serialize)]
pub(crate) struct Report {
    pub(crate) passed: bool,
    pub(crate) lighthouse: Option<String>,
    pub(crate) chrome: Option<String>,
    pub(crate) runs: usize,
    pub(crate) results: Vec<TargetResult>,
    pub(crate) findings: Vec<Finding>,
    #[serde(rename = "static")]
    pub(crate) static_findings: Vec<Diagnostic>,
    pub(crate) baseline: Option<String>,
}

impl Report {
    pub(crate) fn static_errors(&self) -> usize {
        self.static_findings
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .count()
    }

    pub(crate) fn failures(&self) -> usize {
        self.findings.iter().filter(|f| f.fails()).count()
    }
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "byte counts are positive and small"
)]
fn size(value: f64) -> String {
    human_bytes(value.round() as u64)
}

fn score_cell(score: Option<f64>) -> String {
    score.map_or_else(|| "-".to_owned(), format_score)
}

fn metric_cell(key: &str, value: Option<f64>) -> String {
    value.map_or_else(|| "-".to_owned(), |v| format_metric(key, v))
}

fn summary_line(report: &Report) -> String {
    let warnings = report.static_findings.len() - report.static_errors();
    format!(
        "{} target(s), {} budget or regression failure(s), {} static error(s), {} static warning(s)",
        report.results.len(),
        report.failures(),
        report.static_errors(),
        warnings
    )
}

pub(crate) fn pretty(out: &mut dyn Write, report: &Report, style: Style) -> Result<()> {
    for result in &report.results {
        writeln!(
            out,
            "{} {}",
            style.bold(&result.target),
            style.dim(&format!(
                "[{}] median of {} run(s)",
                result.form_factor.name(),
                result.runs
            ))
        )?;
        let scores: Vec<String> = CATEGORIES
            .iter()
            .map(|c| {
                format!(
                    "{} {}",
                    metric_label(c),
                    score_cell(result.median.scores.get(*c).copied())
                )
            })
            .collect();
        writeln!(out, "  {}", scores.join("  "))?;
        let metrics: Vec<String> = METRICS
            .iter()
            .filter_map(|m| {
                result
                    .median
                    .metrics
                    .get(*m)
                    .map(|v| format!("{} {}", metric_label(m), format_metric(m, *v)))
            })
            .collect();
        writeln!(out, "  {}", metrics.join("  "))?;
        if let Some(total) = result.median.resources.get("total") {
            writeln!(
                out,
                "  {} requests, {} transferred",
                total.count,
                size(total.size)
            )?;
        }
        for finding in report
            .findings
            .iter()
            .filter(|f| f.target == result.target && f.form_factor == result.form_factor)
        {
            let mark = if finding.fails() {
                style.red("✗")
            } else {
                style.yellow("!")
            };
            writeln!(out, "  {mark} {}", finding.message)?;
        }
    }
    for diagnostic in &report.static_findings {
        let level = match diagnostic.severity {
            Severity::Error => style.red("error"),
            _ => style.yellow("warn "),
        };
        writeln!(
            out,
            "{}:{} {level} {} {}",
            diagnostic.path,
            diagnostic.line,
            style.dim(&diagnostic.rule),
            diagnostic.message
        )?;
    }
    let mark = if report.passed {
        style.green("✓")
    } else {
        style.red("✗")
    };
    writeln!(out, "{mark} {}", summary_line(report))?;
    Ok(())
}

pub(crate) fn json(out: &mut dyn Write, report: &Report) -> Result<()> {
    serde_json::to_writer_pretty(&mut *out, report)?;
    writeln!(out)?;
    Ok(())
}

fn escape_cell(text: &str) -> String {
    text.replace('|', "\\|").replace('\n', " ")
}

pub(crate) fn markdown(report: &Report) -> String {
    let mut text = String::new();
    let status = if report.passed { "passed" } else { "failed" };
    _ = writeln!(text, "## rasp audit web: {status}\n");
    _ = writeln!(text, "{}\n", summary_line(report));
    if let (Some(lighthouse), Some(chrome)) = (&report.lighthouse, &report.chrome) {
        _ = writeln!(
            text,
            "{lighthouse} on {chrome}, median of {} run(s)\n",
            report.runs
        );
    }
    if !report.results.is_empty() {
        _ = writeln!(
            text,
            "| Target | Form factor | Perf | A11y | Best practices | SEO | LCP | CLS | TBT | Transfer |"
        );
        _ = writeln!(text, "|---|---|---|---|---|---|---|---|---|---|");
        for result in &report.results {
            let m = &result.median;
            _ = writeln!(
                text,
                "| {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |",
                escape_cell(&result.target),
                result.form_factor.name(),
                score_cell(m.scores.get("performance").copied()),
                score_cell(m.scores.get("accessibility").copied()),
                score_cell(m.scores.get("best-practices").copied()),
                score_cell(m.scores.get("seo").copied()),
                metric_cell("lcp", m.metrics.get("lcp").copied()),
                metric_cell("cls", m.metrics.get("cls").copied()),
                metric_cell("tbt", m.metrics.get("tbt").copied()),
                m.resources
                    .get("total")
                    .map_or_else(|| "-".to_owned(), |t| size(t.size)),
            );
        }
        _ = writeln!(text);
    }
    if !report.findings.is_empty() {
        _ = writeln!(text, "### Budgets and regressions\n");
        for finding in &report.findings {
            let mark = if finding.fails() { "**fail**" } else { "warn" };
            _ = writeln!(
                text,
                "- {mark} `{}` [{}] {}",
                escape_cell(&finding.target),
                finding.form_factor.name(),
                finding.message
            );
        }
        _ = writeln!(text);
    }
    if !report.static_findings.is_empty() {
        _ = writeln!(text, "### Static audit\n");
        _ = writeln!(text, "| Level | Rule | Location | Message |");
        _ = writeln!(text, "|---|---|---|---|");
        for diagnostic in &report.static_findings {
            _ = writeln!(
                text,
                "| {} | `{}` | `{}:{}` | {} |",
                diagnostic.severity.label(),
                diagnostic.rule,
                diagnostic.path,
                diagnostic.line,
                escape_cell(&diagnostic.message)
            );
        }
    }
    text
}

fn html_escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn score_class(score: Option<f64>) -> &'static str {
    match score {
        Some(s) if s >= 0.9 => "good",
        Some(s) if s >= 0.5 => "average",
        Some(_) => "poor",
        None => "none",
    }
}

pub(crate) fn html(report: &Report) -> String {
    let mut body = String::new();
    let status = if report.passed { "passed" } else { "failed" };
    _ = write!(
        body,
        "<h1>rasp audit web <span class=\"status {status}\">{status}</span></h1><p>{}</p>",
        html_escape(&summary_line(report))
    );
    if let (Some(lighthouse), Some(chrome)) = (&report.lighthouse, &report.chrome) {
        _ = write!(
            body,
            "<p class=\"meta\">{} on {}, median of {} run(s)</p>",
            html_escape(lighthouse),
            html_escape(chrome),
            report.runs
        );
    }
    for result in &report.results {
        _ = write!(
            body,
            "<section><h2>{} <small>{}</small></h2><div class=\"gauges\">",
            html_escape(&result.target),
            result.form_factor.name()
        );
        for category in CATEGORIES {
            let score = result.median.scores.get(category).copied();
            _ = write!(
                body,
                "<div class=\"gauge {}\"><b>{}</b><span>{}</span></div>",
                score_class(score),
                score_cell(score),
                metric_label(category)
            );
        }
        _ = write!(body, "</div><table><tr><th>Metric</th><th>Median</th></tr>");
        for metric in METRICS {
            if let Some(value) = result.median.metrics.get(metric) {
                _ = write!(
                    body,
                    "<tr><td>{}</td><td>{}</td></tr>",
                    metric_label(metric),
                    format_metric(metric, *value)
                );
            }
        }
        _ = write!(
            body,
            "</table><table><tr><th>Resource</th><th>Requests</th><th>Transfer</th></tr>"
        );
        for (kind, resource) in &result.median.resources {
            _ = write!(
                body,
                "<tr><td>{}</td><td>{}</td><td>{}</td></tr>",
                html_escape(kind),
                resource.count,
                size(resource.size)
            );
        }
        _ = write!(body, "</table><ul class=\"findings\">");
        for finding in report
            .findings
            .iter()
            .filter(|f| f.target == result.target && f.form_factor == result.form_factor)
        {
            let class = if finding.fails() { "fail" } else { "warn" };
            _ = write!(
                body,
                "<li class=\"{class}\">{}</li>",
                html_escape(&finding.message)
            );
        }
        _ = write!(body, "</ul></section>");
    }
    if !report.static_findings.is_empty() {
        _ = write!(
            body,
            "<section><h2>Static audit</h2><table><tr><th>Level</th><th>Rule</th><th>Location</th><th>Message</th></tr>"
        );
        for diagnostic in &report.static_findings {
            _ = write!(
                body,
                "<tr class=\"{}\"><td>{}</td><td title=\"{}\">{}</td><td>{}:{}</td><td>{}</td></tr>",
                diagnostic.severity.label(),
                diagnostic.severity.label(),
                html_escape(rule_description(&diagnostic.rule).unwrap_or_default()),
                html_escape(&diagnostic.rule),
                html_escape(&diagnostic.path),
                diagnostic.line,
                html_escape(&diagnostic.message)
            );
        }
        _ = write!(body, "</table></section>");
    }
    format!(
        "<!doctype html>\n<html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><title>rasp audit web</title><style>{STYLE}</style></head><body><main>{body}</main></body></html>\n"
    )
}

const STYLE: &str = "body{font:15px/1.5 system-ui,sans-serif;margin:0;background:#f6f7f9;color:#1b1f24}main{max-width:960px;margin:0 auto;padding:32px 20px}h1{font-size:24px}h2{font-size:18px;margin:0 0 12px}small{color:#667;font-weight:400}.meta{color:#667}section{background:#fff;border:1px solid #e3e6ea;border-radius:10px;padding:20px;margin:16px 0}.status{font-size:14px;padding:2px 10px;border-radius:99px;vertical-align:middle}.status.passed{background:#dcf5e3;color:#0b6b2c}.status.failed{background:#fde2e1;color:#a4161a}.gauges{display:flex;gap:16px;flex-wrap:wrap;margin-bottom:12px}.gauge{display:flex;flex-direction:column;align-items:center;min-width:110px}.gauge b{font-size:26px;width:64px;height:64px;border-radius:50%;display:flex;align-items:center;justify-content:center;border:5px solid}.gauge.good b{border-color:#0cce6b;color:#0b6b2c}.gauge.average b{border-color:#ffa400;color:#8a5a00}.gauge.poor b{border-color:#ff4e42;color:#a4161a}.gauge.none b{border-color:#ccc;color:#999}table{border-collapse:collapse;width:100%;margin:8px 0}td,th{text-align:left;padding:6px 8px;border-bottom:1px solid #eef0f2}.findings li.fail,tr.error td:first-child{color:#a4161a}.findings li.warn,tr.warning td:first-child{color:#8a5a00}";

pub(crate) fn github(out: &mut dyn Write, report: &Report) -> Result<()> {
    for finding in &report.findings {
        let level = if finding.fails() { "error" } else { "warning" };
        writeln!(
            out,
            "::{level} title=rasp audit {}::{} [{}] {}",
            finding.key,
            finding.target,
            finding.form_factor.name(),
            finding.message
        )?;
    }
    for diagnostic in &report.static_findings {
        let level = if diagnostic.severity == Severity::Error {
            "error"
        } else {
            "warning"
        };
        writeln!(
            out,
            "::{level} file={},line={},title=rasp audit {}::{}",
            diagnostic.path, diagnostic.line, diagnostic.rule, diagnostic.message
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{Report, github, html, markdown};
    use crate::audit::budget::{Finding, FindingKind, TargetResult};
    use crate::audit::config::FormFactor;
    use crate::audit::lighthouse::Measurement;
    use crate::diagnostic::{Diagnostic, Severity};

    fn sample() -> Report {
        let mut median = Measurement::default();
        _ = median.scores.insert("performance".to_owned(), 0.72);
        _ = median.metrics.insert("lcp".to_owned(), 3100.0);
        Report {
            passed: false,
            lighthouse: Some("Lighthouse 13.9.0".to_owned()),
            chrome: Some("Chrome".to_owned()),
            runs: 3,
            results: vec![TargetResult {
                target: "/docs/".to_owned(),
                url: "http://127.0.0.1:1/docs/".to_owned(),
                form_factor: FormFactor::Mobile,
                runs: 3,
                median,
                warnings: Vec::new(),
            }],
            findings: vec![Finding {
                kind: FindingKind::Budget,
                target: "/docs/".to_owned(),
                form_factor: FormFactor::Mobile,
                key: "performance".to_owned(),
                actual: Some(0.72),
                limit: 0.9,
                message: "performance score 72 is below the budget 90".to_owned(),
            }],
            static_findings: vec![Diagnostic {
                rule: "image-alt".to_owned(),
                severity: Severity::Error,
                path: "dist/index.html".to_owned(),
                line: 4,
                column: 1,
                end_line: 4,
                end_column: 1,
                message: "<img src=\"a.png\"> has no alt attribute".to_owned(),
                source: None,
                fixable: false,
            }],
            baseline: None,
        }
    }

    #[test]
    fn markdown_has_table_findings_and_static() {
        let text = markdown(&sample());
        assert!(text.starts_with("## rasp audit web: failed"), "{text}");
        assert!(
            text.contains("| /docs/ | mobile | 72 | - | - | - | 3100 ms |"),
            "{text}"
        );
        assert!(
            text.contains("**fail** `/docs/` [mobile] performance score 72"),
            "{text}"
        );
        assert!(text.contains("`dist/index.html:4`"), "{text}");
    }

    #[test]
    fn html_escapes_and_classes() {
        let page = html(&sample());
        assert!(page.contains("&lt;img src=&quot;a.png&quot;&gt;"), "escape");
        assert!(page.contains("gauge average"), "class");
        assert!(page.contains("status failed"), "status");
    }

    #[test]
    fn github_annotations() {
        let mut out = Vec::new();
        github(&mut out, &sample()).unwrap();
        let text = String::from_utf8(out).unwrap();
        assert!(
            text.contains("::error title=rasp audit performance::/docs/ [mobile]"),
            "{text}"
        );
        assert!(
            text.contains("::error file=dist/index.html,line=4,title=rasp audit image-alt::"),
            "{text}"
        );
    }
}
