use std::fmt::Write as _;

use super::budget::{TargetResult, metric_label};
use super::config::{CATEGORIES, Scope};
use super::lighthouse::Measurement;
use super::problem::Source;
use super::report::{
    Caps, cells, finding_line, left_out, measured_again, more_failures, more_findings, origin_line,
    score_class, static_line, summary_line,
};
use super::static_audit::rule_description;
use super::summary::{Cause, Report, Shared, alike, alike_static};
use crate::style::plural;

const CAPS: Caps = Caps {
    rows: 100_000,
    problems: 1000,
    causes: 15,
    lines: 1000,
};
const HEADS: [&str; 8] = [
    "Perf", "A11y", "Best", "SEO", "LCP", "CLS", "TBT", "Transfer",
];

fn escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn score_cells(body: &mut String, median: &Measurement) {
    for (index, (cell, head)) in cells(median).iter().zip(HEADS).enumerate() {
        let score = CATEGORIES
            .get(index)
            .map(|category| median.scores.get(*category).copied());
        match score {
            Some(score) => {
                _ = write!(
                    body,
                    "<td data-head=\"{head}\"><span class=\"score {}\">{cell}</span></td>",
                    score_class(score)
                );
            }
            None => _ = write!(body, "<td data-head=\"{head}\">{cell}</td>"),
        }
    }
}

fn table_head(body: &mut String, first: &str) {
    _ = write!(
        body,
        "<table class=\"scores\"><thead><tr><th scope=\"col\">{first}</th>"
    );
    for head in HEADS {
        _ = write!(body, "<th scope=\"col\">{head}</th>");
    }
    body.push_str("</tr></thead><tbody>");
}

fn row(body: &mut String, label: &str, detail: &str, median: &Measurement) {
    _ = write!(
        body,
        "<tr><th scope=\"row\"><b>{}</b><small>{}</small></th>",
        escaped(label),
        escaped(detail)
    );
    score_cells(body, median);
    body.push_str("</tr>");
}

fn detail(result: &TargetResult) -> String {
    let mut parts = vec![result.form_factor.name().to_owned()];
    parts.extend(result.name.clone());
    if !result.group.is_empty() && result.group.contains('*') {
        parts.push(result.group.clone());
    }
    parts.join(", ")
}

fn scores(body: &mut String, report: &Report) {
    if !report.medians.is_empty() {
        body.push_str("<section><h2>Medians</h2>");
        table_head(body, "Pages");
        for level in report
            .medians
            .iter()
            .filter(|level| level.scope == Scope::Site)
            .chain(report.medians.iter().filter(|l| l.scope == Scope::Group))
        {
            let about = format!("{}, {} pages", level.form_factor.name(), level.pages);
            row(body, &level.target, &about, &level.median);
        }
        body.push_str("</tbody></table></section>");
    }
    if !report.results.is_empty() {
        body.push_str("<section><h2>Pages, worst first</h2>");
        table_head(body, "Page");
        for result in report.results.iter().take(CAPS.rows) {
            row(body, &result.target, &detail(result), &result.median);
        }
        body.push_str("</tbody></table>");
        if let Some(more) = more_findings(report.results.len(), CAPS.rows) {
            _ = write!(body, "<p>{more}</p>");
        }
        body.push_str("</section>");
    }
}

fn source(body: &mut String, label: &str, source: Option<&Source>) {
    if let Some(source) = source {
        _ = write!(
            body,
            "<p>{label} <code>{}:{}</code></p>",
            escaped(&source.file),
            source.line
        );
    }
}

fn cause(body: &mut String, cause: &Cause) {
    _ = write!(body, "<li><code>{}</code>", escaped(&cause.place.shown()));
    if let Some(message) = &cause.place.message
        && *message != cause.place.shown()
    {
        _ = write!(body, "<p>{}</p>", escaped(message));
    }
    source(body, "Source", cause.source.as_ref());
    source(body, "Built page", cause.place.built.as_ref());
    let times = if cause.elements > 1 {
        format!("{} times on ", cause.elements)
    } else {
        "On ".to_owned()
    };
    let more = cause.pages.saturating_sub(cause.examples.len());
    let tail = if more > 0 {
        format!(" and {more} more")
    } else {
        String::new()
    };
    _ = write!(
        body,
        "<details><summary>{times}{}</summary><p>{}{tail}</p></details></li>",
        plural(cause.pages, "page"),
        escaped(&cause.examples.join(", "))
    );
}

fn problem(body: &mut String, problem: &Shared, pages: usize) {
    body.push_str("<details class=\"problem\"><summary><span class=\"cost\">");
    for (category, lost) in &problem.points {
        _ = write!(
            body,
            "<span>-{lost:.1} {}</span>",
            escaped(metric_label(category))
        );
    }
    _ = write!(
        body,
        "</span><b>{}</b><span class=\"reach\">{} of {pages} pages</span></summary><p>{}",
        escaped(&problem.title),
        problem.pages.len(),
        escaped(&problem.fix)
    );
    if let Some(help) = &problem.help {
        _ = write!(body, " <a href=\"{}\">How to fix it</a>", escaped(help));
    }
    body.push_str("</p><ul>");
    for item in problem.causes.iter().take(CAPS.causes) {
        cause(body, item);
    }
    body.push_str("</ul>");
    let more = problem.causes.len().saturating_sub(CAPS.causes) + problem.more_causes;
    if more > 0 {
        _ = write!(body, "<p>{more} more places are in report.json.</p>");
    }
    body.push_str("</details>");
}

fn problems(body: &mut String, report: &Report) {
    if report.problems.is_empty() {
        return;
    }
    body.push_str(
        "<section><h2>Problems, most expensive first</h2><p class=\"meta\">The points are what one affected page loses on average.</p>",
    );
    let pages = report.pages();
    for item in report.problems.iter().take(CAPS.problems) {
        problem(body, item, pages);
    }
    body.push_str("</section>");
}

fn lines(body: &mut String, title: &str, lines: &[(&str, String)]) {
    if lines.is_empty() {
        return;
    }
    _ = write!(body, "<section><h2>{title}</h2><ul class=\"lines\">");
    for (class, line) in lines {
        _ = write!(body, "<li class=\"{class}\">{line}</li>");
    }
    body.push_str("</ul></section>");
}

fn findings(body: &mut String, report: &Report) {
    let mut found: Vec<(&str, String)> = alike(&report.findings)
        .iter()
        .map(|found| {
            let class = if found.worst.fails() { "fail" } else { "warn" };
            (class, escaped(&finding_line(found)))
        })
        .collect();
    found.extend(report.failed.iter().take(CAPS.lines).map(|failure| {
        let text = format!(
            "{} could not be audited: {}",
            failure.page(),
            failure.message
        );
        ("fail", escaped(&text))
    }));
    found.extend(more_failures(report, CAPS.lines).map(|more| ("fail", more)));
    lines(body, "Budgets and regressions", &found);
    let statics = alike_static(&report.static_findings);
    let mut found: Vec<(&str, String)> = statics
        .iter()
        .take(CAPS.lines)
        .map(|found| {
            let class = if found.first.severity == crate::diagnostic::Severity::Error {
                "fail"
            } else {
                "warn"
            };
            let line = format!(
                "<code>{}:{}</code> {} <small title=\"{}\">{}</small>",
                escaped(&found.first.path),
                found.first.line,
                escaped(&static_line(found)),
                escaped(rule_description(&found.first.rule).unwrap_or_default()),
                escaped(&found.first.rule)
            );
            (class, line)
        })
        .collect();
    found.extend(more_findings(statics.len(), CAPS.lines).map(|more| ("note", more)));
    lines(body, "Static audit", &found);
    let again: Vec<(&str, String)> = measured_again(report, CAPS)
        .iter()
        .map(|line| ("note", escaped(line)))
        .collect();
    lines(body, "Measured again", &again);
    let notes: Vec<(&str, String)> = report
        .notes
        .iter()
        .chain(&left_out(report))
        .map(|note| ("note", escaped(note)))
        .collect();
    lines(body, "Left out", &notes);
}

pub(crate) fn html(report: &Report) -> String {
    let mut body = String::new();
    let status = if report.passed { "passed" } else { "failed" };
    _ = write!(
        body,
        "<h1>rasp audit web <span class=\"status {status}\">{status}</span></h1><p>{}</p>",
        escaped(&summary_line(report))
    );
    if let Some(origin) = origin_line(report) {
        _ = write!(body, "<p class=\"meta\">{}</p>", escaped(&origin));
    }
    scores(&mut body, report);
    problems(&mut body, report);
    findings(&mut body, report);
    format!(
        "<!doctype html>\n<html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><title>rasp audit web</title><style>{STYLE}</style></head><body><main>{body}</main></body></html>\n"
    )
}

const STYLE: &str = concat!(
    ":root{color-scheme:light dark;--back:#f6f7f9;--card:#fff;--text:#1b1f24;--soft:#57606a;--line:#e3e6ea;",
    "--good:#0b6b2c;--good-back:#dcf5e3;--mid:#7a4f00;--mid-back:#fff0cc;--bad:#a4161a;--bad-back:#fde2e1;--link:#0b57d0}",
    "@media(prefers-color-scheme:dark){:root{--back:#0f1216;--card:#181c22;--text:#e6e9ee;--soft:#a3adb8;--line:#2b323b;",
    "--good:#7ee2a0;--good-back:#123a21;--mid:#ffcf70;--mid-back:#40300a;--bad:#ff9d98;--bad-back:#4a1715;--link:#9cc2ff}}",
    "*{box-sizing:border-box}body{font:15px/1.5 system-ui,sans-serif;margin:0;background:var(--back);color:var(--text);overflow-wrap:anywhere}",
    "main{max-width:1200px;margin:0 auto;padding:32px 20px}h1{font-size:24px;margin:0 0 8px}h2{font-size:18px;margin:0 0 12px}",
    "p{margin:0 0 8px}a{color:var(--link)}small,.meta,.reach{color:var(--soft);font-weight:400}",
    "section{background:var(--card);border:1px solid var(--line);border-radius:10px;padding:20px;margin:16px 0}",
    ".status{font-size:14px;padding:2px 10px;border-radius:99px;vertical-align:middle}",
    ".status.passed,.score.good{background:var(--good-back);color:var(--good)}",
    ".status.failed,.score.poor{background:var(--bad-back);color:var(--bad)}",
    ".score.average{background:var(--mid-back);color:var(--mid)}",
    ".score{display:inline-block;min-width:38px;padding:1px 6px;border-radius:6px;text-align:center;font-weight:600}",
    ".scores{border-collapse:collapse;width:100%;font-variant-numeric:tabular-nums}",
    ".scores th,.scores td{padding:7px 10px;border-bottom:1px solid var(--line);text-align:right;white-space:nowrap}",
    ".scores thead th{position:sticky;top:0;background:var(--card);color:var(--soft);font-weight:500}",
    ".scores th:first-child{text-align:left;white-space:normal;overflow-wrap:anywhere;font-weight:400;width:100%}",
    ".scores tbody tr:last-child>*{border-bottom:0}.scores b{font-weight:600;margin-right:8px}",
    "code{font:13px/1.5 ui-monospace,monospace;overflow-wrap:anywhere}",
    ".problem{border-top:1px solid var(--line);padding:10px 0}.problem>summary{display:flex;gap:12px;align-items:baseline;cursor:pointer}",
    ".problem>summary b{flex:1;font-weight:600;overflow-wrap:anywhere}.problem[open]>summary{margin-bottom:8px}",
    ".cost{display:flex;flex-direction:column;min-width:150px;color:var(--bad);font-variant-numeric:tabular-nums}",
    ".problem li{margin:0 0 12px}.problem li p{margin:2px 0}.lines{list-style:none;padding:0;margin:0}",
    ".lines li{padding:7px 0 7px 12px;border-left:3px solid var(--line);margin:0 0 6px;overflow-wrap:anywhere}",
    ".lines .fail{border-color:var(--bad)}.lines .warn{border-color:var(--mid)}",
    "@media(max-width:760px){main{padding:20px 12px}section{padding:14px}",
    ".scores,.scores tbody,.scores tr{display:block}.scores thead{display:none}",
    ".scores tr{display:grid;grid-template-columns:repeat(4,minmax(0,1fr));gap:6px 8px;padding:12px 0;border-bottom:1px solid var(--line)}",
    ".scores tr>*{border:0;padding:0;text-align:left}.scores th:first-child{grid-column:1/-1}",
    ".scores td::before{content:attr(data-head);display:block;font-size:12px;color:var(--soft)}",
    ".problem>summary{flex-wrap:wrap;gap:2px 12px}.problem>summary b{flex:1 0 100%;order:-1}.cost{flex-direction:row;gap:10px;min-width:0}",
    ".problem ul{padding-left:18px}}"
);
