use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::Write;

use anyhow::Result;

use super::budget::{
    Aggregate, TargetResult, format_metric, format_score, format_value, metric_label,
};
use super::config::{CATEGORIES, Scope};
pub(crate) use super::html::html;
use super::lighthouse::Measurement;
use super::pages::Reason;
use super::static_audit::human_bytes;
use super::summary::{Alike, AlikeStatic, Cause, Report, Shared, alike, alike_static};
use crate::diagnostic::Severity;
use crate::style::{Style, plural};

const MOST_ANNOTATIONS: usize = 100;
const SHOWN_METRICS: [&str; 3] = ["lcp", "cls", "tbt"];

#[derive(Debug, Clone, Copy)]
pub(crate) struct Caps {
    pub(crate) rows: usize,
    pub(crate) problems: usize,
    pub(crate) causes: usize,
    pub(crate) lines: usize,
}

const TERMINAL: Caps = Caps {
    rows: 40,
    problems: 15,
    causes: 3,
    lines: 30,
};
const DOCUMENT: Caps = Caps {
    rows: 200,
    problems: 40,
    causes: 5,
    lines: 100,
};
pub(crate) const COMMENT: Caps = Caps {
    rows: 10,
    problems: 10,
    causes: 2,
    lines: 15,
};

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

fn transfer_cell(median: &Measurement) -> String {
    median
        .resources
        .get("total")
        .map_or_else(|| "-".to_owned(), |total| size(total.size))
}

pub(crate) fn cells(median: &Measurement) -> Vec<String> {
    CATEGORIES
        .iter()
        .map(|category| score_cell(median.scores.get(*category).copied()))
        .chain(
            SHOWN_METRICS
                .iter()
                .map(|metric| metric_cell(metric, median.metrics.get(*metric).copied())),
        )
        .chain(std::iter::once(transfer_cell(median)))
        .collect()
}

pub(crate) fn summary_line(report: &Report) -> String {
    let warnings = report.static_findings.len() - report.static_errors();
    let mut text = String::new();
    if report.lighthouse.is_some() {
        _ = write!(
            text,
            "{}, {} budget or regression failure(s), ",
            plural(report.pages(), "page"),
            report.failures()
        );
    }
    _ = write!(
        text,
        "{} static error(s), {warnings} static warning(s)",
        report.static_errors()
    );
    if !report.failed.is_empty() {
        _ = write!(
            text,
            ", {} could not be audited",
            plural(report.failed.len(), "result")
        );
    }
    if report.reused > 0 {
        _ = write!(text, ", {} unchanged since the last run", report.reused);
    }
    text
}

pub(crate) fn origin_line(report: &Report) -> Option<String> {
    let lighthouse = report.lighthouse.as_ref()?;
    let chrome = report.chrome.as_ref()?;
    let mut text = format!("{lighthouse} on {chrome}, median of {} run(s)", report.runs);
    if report.results.iter().any(|r| r.measured_again.is_some()) {
        _ = write!(text, " ({} for a page measured again)", 2 * report.runs);
    }
    if let Some(shard) = report.shard {
        _ = write!(text, ", shard {shard}");
    }
    if let Some(baseline) = &report.baseline {
        _ = write!(text, ", compared with {baseline}");
    }
    Some(text)
}

pub(crate) fn left_out(report: &Report) -> Vec<String> {
    let mut counts: BTreeMap<Reason, (usize, BTreeMap<&str, usize>, &str)> = BTreeMap::new();
    for page in &report.left_out {
        let (count, groups, _) = counts
            .entry(page.reason)
            .or_insert_with(|| (0, BTreeMap::new(), &page.page));
        *count += 1;
        if !page.group.is_empty() {
            *groups.entry(&page.group).or_default() += 1;
        }
    }
    counts
        .into_iter()
        .map(|(reason, (count, groups, example))| {
            let mut largest: Vec<(&str, usize)> = groups.into_iter().collect();
            largest.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
            let more = largest.len().saturating_sub(8);
            let mut shown: Vec<String> = largest
                .iter()
                .take(8)
                .map(|(group, count)| format!("{group} ({count})"))
                .collect();
            if more > 0 {
                shown.push(format!("{} more", plural(more, "group")));
            }
            let place = if shown.is_empty() {
                format!("such as {example}")
            } else {
                shown.join(", ")
            };
            format!("{} {}: {place}", plural(count, "page"), reason.text())
        })
        .collect()
}

pub(crate) fn measured_again(report: &Report, caps: Caps) -> Vec<String> {
    let mut lines: Vec<String> = report
        .results
        .iter()
        .filter_map(|result| {
            let again = result.measured_again.as_ref()?;
            let [first, second] = &again.measurements;
            let compared: Vec<String> = again
                .because
                .iter()
                .map(|key| {
                    let label = metric_label(key);
                    let [first, second, both] =
                        [first, second, &result.median].map(|one| format_value(one, key));
                    if first == both && second == both {
                        format!("{label} {both} both times")
                    } else {
                        format!("{label} {first}, then {second}, so {both} counts")
                    }
                })
                .collect();
            Some(format!(
                "{} was measured again: {}",
                result.key(),
                compared.join("; ")
            ))
        })
        .collect();
    let more = lines.len().saturating_sub(caps.lines);
    if more > 0 {
        lines.truncate(caps.lines);
        lines.push(format!(
            "{more} more measured again; the JSON report has all of them"
        ));
    }
    lines
}

fn points(problem: &Shared) -> String {
    problem
        .points
        .iter()
        .map(|(category, lost)| format!("-{lost:.1} {}", metric_label(category)))
        .collect::<Vec<_>>()
        .join(", ")
}

fn clipped(text: &str, most: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= most {
        return flat;
    }
    let mut short: String = flat.chars().take(most.saturating_sub(3)).collect();
    short.push_str("...");
    short
}

fn cause_place(cause: &Cause) -> String {
    let at = |source: &super::problem::Source| format!("{}:{}", source.file, source.line);
    cause
        .source
        .as_ref()
        .or(cause.place.built.as_ref())
        .map_or_else(String::new, at)
}

fn cause_reach(cause: &Cause) -> String {
    let pages = plural(cause.pages, "page");
    if cause.elements > 1 {
        format!("{} times on {pages}", cause.elements)
    } else {
        format!("on {pages}")
    }
}

fn others(names: &[&str], what: &str) -> String {
    if names.is_empty() {
        return String::new();
    }
    let few = names.iter().take(3).copied().collect::<Vec<_>>().join(", ");
    let such = if names.len() > 3 { "such as " } else { "" };
    format!(" (and {}: {such}{few})", plural_more(names.len(), what))
}

fn plural_more(count: usize, what: &str) -> String {
    if count == 1 {
        format!("1 more {what}")
    } else {
        format!("{count} more {what}s")
    }
}

const fn scope_noun(scope: Scope) -> &'static str {
    match scope {
        Scope::Group => "group",
        Scope::Page | Scope::Site => "page",
    }
}

pub(crate) fn finding_line(found: &Alike<'_>) -> String {
    format!(
        "{} [{}] {}{}",
        found.worst.target,
        found.worst.form_factor.name(),
        found.worst.message,
        others(&found.others, scope_noun(found.worst.scope))
    )
}

pub(crate) fn more_failures(report: &Report, shown: usize) -> Option<String> {
    let more = report
        .failed
        .len()
        .checked_sub(shown)
        .filter(|more| *more > 0)?;
    Some(format!(
        "{} more could not be audited; report.json has all of them",
        plural(more, "result")
    ))
}

pub(crate) fn more_findings(all: usize, shown: usize) -> Option<String> {
    let more = all.checked_sub(shown).filter(|more| *more > 0)?;
    Some(format!("{more} more are in report.json"))
}

pub(crate) fn static_line(found: &AlikeStatic<'_>) -> String {
    format!("{}{}", found.first.message, others(&found.others, "page"))
}

fn result_cell(result: &TargetResult) -> String {
    let name = result
        .name
        .as_ref()
        .map_or_else(String::new, |name| format!(" {}", escape_cell(name)));
    format!("{}{name}", code(&result.target))
}

fn result_label(result: &TargetResult) -> String {
    let name = result
        .name
        .as_ref()
        .map_or_else(String::new, |name| format!(" {name}"));
    format!("{}{name}", result.target)
}

fn aggregate_label(level: &Aggregate) -> String {
    format!(
        "{} [{}], median of {} pages",
        level.target,
        level.form_factor.name(),
        level.pages
    )
}

const HEADS: [&str; 8] = ["Perf", "A11y", "BP", "SEO", "LCP", "CLS", "TBT", "Size"];

fn painted(style: Style, score: Option<f64>, text: &str) -> String {
    match score_class(score) {
        "good" => style.green(text),
        "average" => style.yellow(text),
        "poor" => style.red(text),
        _ => style.dim(text),
    }
}

fn table_row(median: &Measurement, label: &str, widths: &[usize], style: Style) -> String {
    let mut line = String::new();
    for (index, (cell, width)) in cells(median).iter().zip(widths).enumerate() {
        let padded = format!("{cell:>width$}");
        let shown = CATEGORIES.get(index).map_or_else(
            || padded.clone(),
            |category| painted(style, median.scores.get(*category).copied(), &padded),
        );
        line.push_str(&shown);
        line.push_str("  ");
    }
    line.push_str(label);
    line
}

fn pretty_table(out: &mut dyn Write, report: &Report, style: Style) -> Result<()> {
    if report.results.is_empty() {
        return Ok(());
    }
    let shown: Vec<&TargetResult> = report.results.iter().take(TERMINAL.rows).collect();
    let site: Vec<&Aggregate> = report.medians.iter().take(TERMINAL.rows).collect();
    let mut widths: Vec<usize> = HEADS.iter().map(|head| head.len()).collect();
    for median in shown
        .iter()
        .map(|result| &result.median)
        .chain(site.iter().map(|level| &level.median))
    {
        for (width, cell) in widths.iter_mut().zip(cells(median)) {
            *width = (*width).max(cell.len());
        }
    }
    let mut head = String::new();
    for (name, width) in HEADS.iter().zip(&widths) {
        _ = write!(head, "{name:>width$}  ");
    }
    writeln!(out, "{}", style.dim(&format!("{head}Page, worst first")))?;
    for result in &shown {
        let label = format!(
            "{} {}",
            style.bold(&result_label(result)),
            style.dim(&format!("[{}]", result.form_factor.name()))
        );
        writeln!(out, "{}", table_row(&result.median, &label, &widths, style))?;
    }
    if report.results.len() > shown.len() {
        writeln!(
            out,
            "{}",
            style.dim(&format!(
                "and {} better results; --format json or --report-dir has all of them",
                report.results.len() - shown.len()
            ))
        )?;
    }
    if !site.is_empty() {
        writeln!(out)?;
    }
    for level in site {
        let label = style.dim(&aggregate_label(level));
        writeln!(out, "{}", table_row(&level.median, &label, &widths, style))?;
    }
    writeln!(out)?;
    Ok(())
}

fn pretty_problems(out: &mut dyn Write, report: &Report, style: Style) -> Result<()> {
    if report.problems.is_empty() {
        return Ok(());
    }
    writeln!(
        out,
        "{}",
        style.dim("Problems, with the points each one costs on the pages it affects")
    )?;
    let pages = report.pages();
    for problem in report.problems.iter().take(TERMINAL.problems) {
        writeln!(
            out,
            "{} {} {}",
            style.red(&points(problem)),
            style.bold(&problem.title),
            style.dim(&format!("{} of {pages} pages", problem.pages.len()))
        )?;
        for cause in problem.causes.iter().take(TERMINAL.causes) {
            let place = cause_place(cause);
            writeln!(
                out,
                "    {} {}{}{}",
                clipped(&cause.place.shown(), 100),
                style.dim(&cause_reach(cause)),
                if place.is_empty() { "" } else { " " },
                style.cyan(&place)
            )?;
        }
        let more = problem.causes.len().saturating_sub(TERMINAL.causes) + problem.more_causes;
        if more > 0 {
            writeln!(out, "    {}", style.dim(&format!("and {more} more")))?;
        }
    }
    let more = report.problems.len().saturating_sub(TERMINAL.problems);
    if more > 0 {
        writeln!(
            out,
            "{}",
            style.dim(&format!("and {more} smaller problems"))
        )?;
    }
    writeln!(out)?;
    Ok(())
}

fn pretty_static(out: &mut dyn Write, report: &Report, style: Style) -> Result<()> {
    let found = alike_static(&report.static_findings);
    for alike in found.iter().take(TERMINAL.lines) {
        let level = match alike.first.severity {
            Severity::Error => style.red("error"),
            _ => style.yellow("warn "),
        };
        writeln!(
            out,
            "{}:{} {level} {} {}",
            alike.first.path,
            alike.first.line,
            style.dim(&alike.first.rule),
            static_line(alike)
        )?;
    }
    if found.len() > TERMINAL.lines {
        writeln!(
            out,
            "{}",
            style.dim(&format!(
                "and {} more static findings; --format json has all of them",
                found.len() - TERMINAL.lines
            ))
        )?;
    }
    Ok(())
}

pub(crate) fn pretty(out: &mut dyn Write, report: &Report, style: Style) -> Result<()> {
    pretty_table(out, report, style)?;
    pretty_problems(out, report, style)?;
    for found in alike(&report.findings) {
        let mark = if found.worst.fails() {
            style.red("✗")
        } else {
            style.yellow("!")
        };
        writeln!(out, "{mark} {}", finding_line(&found))?;
    }
    for failure in report.failed.iter().take(TERMINAL.lines) {
        writeln!(
            out,
            "{} {} could not be audited: {}",
            style.red("✗"),
            failure.page(),
            failure.message
        )?;
    }
    if let Some(more) = more_failures(report, TERMINAL.lines) {
        writeln!(out, "{} {more}", style.red("✗"))?;
    }
    pretty_static(out, report, style)?;
    let again = measured_again(report, TERMINAL);
    for note in again.iter().chain(&report.notes).chain(&left_out(report)) {
        writeln!(out, "{} {note}", style.dim("note:"))?;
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

fn means_more_on_github(word: &str) -> bool {
    let lower = word.to_ascii_lowercase();
    lower.contains(['@', '#', '['])
        || lower.contains("://")
        || lower.contains("www.")
        || lower.match_indices("gh-").any(|(at, _)| {
            let before = lower.get(..at).and_then(|text| text.chars().next_back());
            !before.is_some_and(char::is_alphanumeric)
        })
        || lower
            .split(|c: char| !c.is_ascii_alphanumeric())
            .any(|run| run.len() >= 7 && run.bytes().all(|byte| byte.is_ascii_hexdigit()))
}

fn escaped(text: &str) -> String {
    let mut safe = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => safe.push_str("&amp;"),
            '<' => safe.push_str("&lt;"),
            '>' => safe.push_str("&gt;"),
            '\\' | '|' | '[' | ']' | '*' | '_' | '~' | '$' => {
                safe.push('\\');
                safe.push(c);
            }
            c => safe.push(c),
        }
    }
    safe
}

fn in_code(text: &str) -> String {
    format!("`{}`", text.replace('`', "'").replace('|', "\\|"))
}

fn escape_cell(text: &str) -> String {
    let mut text = text.replace(['\n', '\r'], " ");
    let outside = |part: &(usize, &str)| part.0.is_multiple_of(2);
    let loose = text
        .split('`')
        .enumerate()
        .filter(outside)
        .any(|(_, part)| part.split(' ').any(means_more_on_github));
    if loose || text.contains("``") || !text.matches('`').count().is_multiple_of(2) {
        text = text.replace('`', "'");
        return text
            .split(' ')
            .map(|word| {
                if means_more_on_github(word) {
                    in_code(word)
                } else {
                    escaped(word)
                }
            })
            .collect::<Vec<_>>()
            .join(" ");
    }
    text.split('`')
        .enumerate()
        .map(|part| {
            if outside(&part) {
                escaped(part.1)
            } else {
                in_code(part.1)
            }
        })
        .collect()
}

fn code(text: &str) -> String {
    in_code(&clipped(text, 140))
}

fn markdown_table(text: &mut String, report: &Report, caps: Caps) {
    if report.results.is_empty() {
        return;
    }
    _ = writeln!(
        text,
        "| Page | Form factor | Perf | A11y | Best practices | SEO | LCP | CLS | TBT | Transfer |"
    );
    _ = writeln!(text, "|---|---|---|---|---|---|---|---|---|---|");
    for level in report.medians.iter().filter(|l| l.scope == Scope::Site) {
        _ = writeln!(
            text,
            "| **{}** | {} | {} |",
            level.target,
            level.form_factor.name(),
            cells(&level.median).join(" | ")
        );
    }
    for result in report.results.iter().take(caps.rows) {
        _ = writeln!(
            text,
            "| {} | {} | {} |",
            result_cell(result),
            result.form_factor.name(),
            cells(&result.median).join(" | ")
        );
    }
    _ = writeln!(text);
    let more = report.results.len().saturating_sub(caps.rows);
    if more > 0 {
        _ = writeln!(text, "{more} better results are in the full report.\n");
    }
}

fn is_plain_link(link: &str) -> bool {
    link.starts_with("https://")
        && !link.contains(|c: char| c.is_whitespace() || matches!(c, '(' | ')' | '<' | '>' | '|'))
}

fn markdown_problems(text: &mut String, report: &Report, caps: Caps) {
    if report.problems.is_empty() {
        return;
    }
    _ = writeln!(text, "### Problems\n");
    _ = writeln!(text, "| Points per page | Problem | Pages | Where |");
    _ = writeln!(text, "|---|---|---|---|");
    let pages = report.pages();
    for problem in report.problems.iter().take(caps.problems) {
        let mut places: Vec<String> = problem
            .causes
            .iter()
            .take(caps.causes)
            .map(|cause| {
                let place = cause_place(cause);
                let at = if place.is_empty() {
                    place
                } else {
                    format!(" in {}", code(&place))
                };
                format!("{}{at} {}", code(&cause.place.shown()), cause_reach(cause))
            })
            .collect();
        let more = problem.causes.len().saturating_sub(caps.causes) + problem.more_causes;
        if more > 0 {
            places.push(format!("and {more} more"));
        }
        let title = escape_cell(&problem.title);
        let title = match &problem.help {
            Some(help) if is_plain_link(help) => {
                format!("[{title}]({help})")
            }
            _ => title,
        };
        _ = writeln!(
            text,
            "| {} | {title} | {} of {pages} | {} |",
            points(problem),
            problem.pages.len(),
            places.join("<br>")
        );
    }
    _ = writeln!(text);
    let more = report.problems.len().saturating_sub(caps.problems);
    if more > 0 {
        _ = writeln!(text, "{more} smaller problems are in the full report.\n");
    }
}

fn changed(before: f64, now: f64) -> String {
    format!("{} → {}", format_score(before), format_score(now))
}

fn markdown_changes(text: &mut String, report: &Report, caps: Caps) {
    let Some(changes) = &report.changes else {
        return;
    };
    _ = writeln!(text, "### Changes against the baseline\n");
    if changes.is_empty() {
        _ = writeln!(text, "No score and no problem changed.\n");
        return;
    }
    let (better, worse): (Vec<_>, Vec<_>) = changes.scores.iter().partition(|c| c.better());
    if !changes.scores.is_empty() {
        _ = writeln!(
            text,
            "{} worse, {} better.\n",
            plural(worse.len(), "score"),
            plural(better.len(), "score")
        );
        _ = writeln!(text, "| Page | Form factor | Category | Score |");
        _ = writeln!(text, "|---|---|---|---|");
        let half = caps.rows.div_ceil(2);
        for change in worse
            .iter()
            .take(half)
            .chain(better.iter().rev().take(half))
        {
            _ = writeln!(
                text,
                "| {} | {} | {} | {} |",
                code(&change.target),
                change.form_factor.name(),
                metric_label(&change.key),
                changed(change.before, change.now)
            );
        }
        _ = writeln!(text);
    }
    for problem in changes.problems.iter().take(caps.lines) {
        let state = match (problem.before, problem.now) {
            (0, now) => format!("**new** on {}", plural(now, "page")),
            (before, 0) => format!("fixed on {}", plural(before, "page")),
            (before, now) => format!("on {before} → {now} pages"),
        };
        _ = writeln!(text, "- {}: {state}", escape_cell(&problem.title));
    }
    if !changes.new_pages.is_empty() {
        _ = writeln!(
            text,
            "- {} not in the baseline",
            plural(changes.new_pages.len(), "page")
        );
    }
    _ = writeln!(text);
}

fn markdown_findings(text: &mut String, report: &Report, caps: Caps) {
    let found = alike(&report.findings);
    if !found.is_empty() {
        _ = writeln!(text, "### Budgets and regressions\n");
        for alike in found.iter().take(caps.lines) {
            let mark = if alike.worst.fails() {
                "**fail**"
            } else {
                "warn"
            };
            _ = writeln!(
                text,
                "- {mark} {} [{}] {}{}",
                code(&alike.worst.target),
                alike.worst.form_factor.name(),
                alike.worst.message,
                escape_cell(&others(&alike.others, scope_noun(alike.worst.scope)))
            );
        }
        if let Some(more) = more_findings(found.len(), caps.lines) {
            _ = writeln!(text, "- {more}");
        }
        _ = writeln!(text);
    }
    if !report.failed.is_empty() {
        _ = writeln!(text, "### Not audited\n");
        for failure in report.failed.iter().take(caps.lines) {
            _ = writeln!(
                text,
                "- **fail** {} {}",
                code(&failure.page()),
                code(&failure.message)
            );
        }
        if let Some(more) = more_failures(report, caps.lines) {
            _ = writeln!(text, "- **fail** {more}");
        }
        _ = writeln!(text);
    }
    let found = alike_static(&report.static_findings);
    if !found.is_empty() {
        _ = writeln!(text, "### Static audit\n");
        _ = writeln!(text, "| Level | Rule | Location | Message |");
        _ = writeln!(text, "|---|---|---|---|");
        for alike in found.iter().take(caps.lines) {
            _ = writeln!(
                text,
                "| {} | `{}` | {} | {} |",
                alike.first.severity.label(),
                alike.first.rule,
                code(&format!("{}:{}", alike.first.path, alike.first.line)),
                escape_cell(&static_line(alike))
            );
        }
        _ = writeln!(text);
        if found.len() > caps.lines {
            _ = writeln!(
                text,
                "{} more static findings are in the full report.\n",
                found.len() - caps.lines
            );
        }
    }
}

pub(crate) fn markdown_with(report: &Report, caps: Caps) -> String {
    let mut text = String::new();
    let status = if report.passed { "passed" } else { "failed" };
    _ = writeln!(text, "## rasp audit web: {status}\n");
    _ = writeln!(text, "{}\n", summary_line(report));
    if let Some(origin) = origin_line(report) {
        _ = writeln!(text, "{origin}\n");
    }
    markdown_changes(&mut text, report, caps);
    markdown_table(&mut text, report, caps);
    markdown_problems(&mut text, report, caps);
    markdown_findings(&mut text, report, caps);
    let again = measured_again(report, caps);
    if !again.is_empty() {
        _ = writeln!(text, "### Measured again\n");
        for line in &again {
            _ = writeln!(text, "- {}", escape_cell(line));
        }
        _ = writeln!(text);
    }
    let notes = left_out(report);
    if !report.notes.is_empty() || !notes.is_empty() {
        _ = writeln!(text, "### Left out\n");
        for note in report.notes.iter().take(caps.lines).chain(&notes) {
            _ = writeln!(text, "- {}", escape_cell(note));
        }
        let more = report.notes.len().saturating_sub(caps.lines);
        if more > 0 {
            _ = writeln!(text, "- {more} more notes are in the full report");
        }
        _ = writeln!(text);
    }
    text
}

pub(crate) fn markdown(report: &Report) -> String {
    markdown_with(report, DOCUMENT)
}

pub(crate) fn score_class(score: Option<f64>) -> &'static str {
    match score {
        Some(s) if s >= 0.9 => "good",
        Some(s) if s >= 0.5 => "average",
        Some(_) => "poor",
        None => "none",
    }
}

fn command_value(text: &str) -> String {
    text.replace('%', "%25")
        .replace('\r', "%0D")
        .replace('\n', "%0A")
}

pub(crate) fn inert(text: &str) -> String {
    text.split_inclusive(['\n', '\r'])
        .map(|line| {
            let line = line.replace("##[", "# #[");
            if line.trim_start().starts_with("::") {
                format!("| {}", line.trim_start())
            } else {
                line
            }
        })
        .collect()
}

fn command_property(text: &str) -> String {
    command_value(text).replace(':', "%3A").replace(',', "%2C")
}

pub(crate) fn github(out: &mut dyn Write, report: &Report) -> Result<()> {
    for found in alike(&report.findings) {
        let level = if found.worst.fails() {
            "error"
        } else {
            "warning"
        };
        writeln!(
            out,
            "::{level} title=rasp audit {}::{}",
            found.worst.key,
            command_value(&finding_line(&found))
        )?;
    }
    for failure in report.failed.iter().take(MOST_ANNOTATIONS) {
        writeln!(
            out,
            "::error title=rasp audit::{}",
            command_value(&format!(
                "{} could not be audited: {}",
                failure.page(),
                failure.message
            ))
        )?;
    }
    if let Some(more) = more_failures(report, MOST_ANNOTATIONS) {
        writeln!(out, "::error title=rasp audit::{more}")?;
    }
    let found = alike_static(&report.static_findings);
    let more = found.len().saturating_sub(MOST_ANNOTATIONS);
    if more > 0 {
        let level = match found.get(MOST_ANNOTATIONS) {
            Some(first) if first.first.severity == Severity::Error => "error",
            _ => "warning",
        };
        writeln!(
            out,
            "::{level} title=rasp audit::{more} more static findings are not annotated; report.json has all of them"
        )?;
    }
    for found in found.into_iter().take(MOST_ANNOTATIONS) {
        let level = if found.first.severity == Severity::Error {
            "error"
        } else {
            "warning"
        };
        writeln!(
            out,
            "::{level} file={},line={},title=rasp audit {}::{}",
            command_property(&found.first.path),
            found.first.line,
            found.first.rule,
            command_value(&static_line(&found))
        )?;
    }
    Ok(())
}

#[cfg(test)]
pub(super) mod tests {
    use super::{COMMENT, github, html, markdown, markdown_with, pretty};
    use crate::audit::budget::{Finding, FindingKind, TargetResult};
    use crate::audit::config::{FormFactor, Scope};
    use crate::audit::lighthouse::Measurement;
    use crate::audit::pages::{LeftOut, Reason};
    use crate::audit::problem::{Place, Source};
    use crate::audit::summary::{Cause, Change, Changes, ProblemChange, Report, Shared};
    use crate::diagnostic::{Diagnostic, Severity};
    use crate::style::Style;

    pub(in crate::audit) fn sample() -> Report {
        let mut median = Measurement::default();
        _ = median.scores.insert("performance".to_owned(), 0.72);
        _ = median.metrics.insert("lcp".to_owned(), 3100.0);
        let finding = |target: &str, actual: f64| Finding {
            kind: FindingKind::Budget,
            scope: Scope::Page,
            target: target.to_owned(),
            form_factor: FormFactor::Mobile,
            key: "performance".to_owned(),
            actual: Some(actual),
            limit: 0.9,
            message: format!(
                "performance score {:.0} is below the budget 90",
                actual * 100.0
            ),
        };
        let picture = |path: &str| Diagnostic {
            rule: "image-alt".to_owned(),
            severity: Severity::Error,
            path: path.to_owned(),
            line: 4,
            column: 1,
            end_line: 4,
            end_column: 1,
            message: "<img src=\"a.png\"> has no alt attribute".to_owned(),
            source: None,
            fixable: false,
        };
        Report {
            lighthouse: Some("Lighthouse 13.9.0".to_owned()),
            chrome: Some("Chrome".to_owned()),
            runs: 3,
            results: vec![TargetResult {
                target: "/docs/".to_owned(),
                url: "http://127.0.0.1:1/docs/".to_owned(),
                runs: 3,
                median,
                ..TargetResult::default()
            }],
            left_out: vec![LeftOut {
                reason: Reason::Sample,
                group: "/blog/*".to_owned(),
                page: "/blog/x".to_owned(),
            }],
            problems: vec![Shared {
                audit: "image-alt".to_owned(),
                title: "Images have no <alt>".to_owned(),
                fix: "Describe the image.".to_owned(),
                help: Some("https://example.test/alt".to_owned()),
                points: [("accessibility".to_owned(), 7.25)].into(),
                results: 1,
                pages: vec!["/docs/".to_owned()],
                causes: vec![Cause {
                    place: Place {
                        element: Some("<img src=\"a.png\">".to_owned()),
                        ..Place::default()
                    },
                    pages: 1,
                    elements: 2,
                    examples: vec!["/docs/".to_owned()],
                    source: Some(Source {
                        file: "src/Logo.astro".to_owned(),
                        line: 7,
                    }),
                }],
                more_causes: 0,
            }],
            findings: vec![finding("/docs/a/", 0.8), finding("/docs/", 0.72)],
            static_findings: vec![picture("dist/index.html"), picture("dist/b.html")],
            changes: Some(Changes {
                scores: vec![Change {
                    target: "/docs/".to_owned(),
                    form_factor: FormFactor::Mobile,
                    key: "performance".to_owned(),
                    before: 0.95,
                    now: 0.72,
                }],
                problems: vec![ProblemChange {
                    audit: "image-alt".to_owned(),
                    title: "Images".to_owned(),
                    before: 0,
                    now: 1,
                }],
                new_pages: Vec::new(),
            }),
            ..Report::default()
        }
    }

    #[test]
    fn the_terminal_shows_pages_then_problems_then_one_line_per_finding() {
        let mut out = Vec::new();
        pretty(&mut out, &sample(), Style { color: false }).unwrap();
        let text = String::from_utf8(out).unwrap();
        for expected in [
            "  72     -   -    -  3100 ms    -    -     -  /docs/ [mobile]",
            "-7.2 accessibility Images have no <alt> 1 of 1 pages",
            "<img src=\"a.png\"> 2 times on 1 page src/Logo.astro:7",
            "✗ /docs/ [mobile] performance score 72 is below the budget 90 (and 1 more page: /docs/a/)",
            "dist/index.html:4 error image-alt <img src=\"a.png\"> has no alt attribute (and 1 more page: dist/b.html)",
            "1 page left out by the sample: /blog/* (1)",
        ] {
            assert!(text.contains(expected), "{expected}\n{text}");
        }
    }

    #[test]
    fn markdown_has_table_findings_and_static() {
        let text = markdown(&sample());
        assert!(text.starts_with("## rasp audit web: failed"), "{text}");
        for expected in [
            "| `/docs/` | mobile | 72 | - | - | - | 3100 ms |",
            "**fail** `/docs/` [mobile] performance score 72",
            "`dist/index.html:4`",
            "| `/docs/` | mobile | performance | 95 → 72 |",
            "- Images: **new** on 1 page",
            "[Images have no &lt;alt&gt;](https://example.test/alt)",
            "`<img src=\"a.png\">` in `src/Logo.astro:7` 2 times on 1 page",
        ] {
            assert!(text.contains(expected), "{expected}\n{text}");
        }
    }

    #[test]
    fn a_comment_is_capped() {
        let mut report = sample();
        report.results = vec![report.results[0].clone(); 500];
        let text = markdown_with(&report, COMMENT);
        assert!(text.contains("490 better results"), "{text}");
        assert!(text.len() < 10_000, "{}", text.len());
    }

    #[test]
    fn html_escapes_and_classes() {
        let page = html(&sample());
        assert!(page.contains("&lt;img src=&quot;a.png&quot;&gt;"), "escape");
        assert!(page.contains("class=\"score average\""), "class");
        assert!(page.contains("status failed"), "status");
        assert!(!page.contains("src=\"http"), "offline");
    }

    #[test]
    fn github_annotations() {
        let mut out = Vec::new();
        let mut report = sample();
        report.static_findings[0].path = "dist/a,b.html".to_owned();
        report.findings[0].target = "/50%\n::error::x".to_owned();
        github(&mut out, &report).unwrap();
        let text = String::from_utf8(out).unwrap();
        assert!(
            text.contains("::error title=rasp audit performance::/docs/ [mobile]"),
            "{text}"
        );
        assert!(
            text.contains("::error file=dist/a%2Cb.html,line=4,title=rasp audit image-alt::"),
            "{text}"
        );
        assert_eq!(text.lines().count(), 2, "no line comes from a page: {text}");
    }

    #[test]
    fn text_from_a_site_cannot_leave_its_cell_or_start_a_command() {
        for (given, shown) in [
            ("a `b|[c]` <i>\nd_e_", "a `b\\|[c]` &lt;i&gt; d\\_e\\_"),
            ("a `b` @me", "a 'b' `@me`"),
            ("x``y`![a](b)```z", "`x''y'![a](b)'''z`"),
            ("&#64;me", "`&#64;me`"),
            ("see WWW.evil.test, or", "see `WWW.evil.test,` or"),
            (
                "acme/shop#1 GH-12 /deadbeef1/",
                "`acme/shop#1` `GH-12` `/deadbeef1/`",
            ),
            ("src=\"GH-12\" high-1", "`src=\"GH-12\"` high-1"),
            ("a&amp;b", "a&amp;amp;b"),
        ] {
            assert_eq!(super::escape_cell(given), shown);
        }
        assert_eq!(
            super::inert("ok\n  ::error::x\n##[group]y\n"),
            "ok\n| ::error::x\n# #[group]y\n"
        );
    }
}
