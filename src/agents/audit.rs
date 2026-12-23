use std::sync::atomic::AtomicBool;

use serde_json::{Value, json};

use super::commands::items;
use super::mcp::{CANCELLED, ToolError, ToolResult, bool_arg, limited, project, shorten};
use crate::child;

const MOST_WORST: usize = 20;
const MOST_PAGES: usize = 10;
const MOST_CAUSES: usize = 3;
const MOST_PROBLEMS: usize = 25;
const MOST_NOTES: usize = 10;
const TEXT_BUDGET: usize = 300;

pub(super) fn tool() -> Value {
    let globs = |description: &str| json!({ "type": "array", "items": { "type": "string" }, "description": description });
    let listed = |description: &str| json!({ "type": "array", "items": { "type": "object" }, "description": description });
    json!({
        "name": "audit",
        "title": "Audit the pages of a site",
        "description": "Run Lighthouse on every page of a built site, or on live URLs, and get the problems grouped by cause: how many pages each one affects, the points it costs, the element, the source file when known, and what to change. Build the site first. It starts Chrome, and each Lighthouse run takes about 10 seconds: by default 3 runs per page and form factor, and 3 more when it fails on speed; pass `sample: 1` for one page of each template, `pages` for the pages you changed, or `static_only: true` for checks that need no browser. Pages that did not change since the last run are not audited again, so after a client timeout call it again to continue.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "target": { "type": "string", "description": "A built folder in the project, or an http(s) URL. Default: `dir` and `urls` under [audit.web] in rasp.toml" },
                "pages": globs("Only these pages, such as [\"/\", \"/docs/\"]. Default: every page of the folder"),
                "sitemap": { "type": "boolean", "description": "Take the pages of a URL from its sitemap; without it only the URL itself is audited", "default": false },
                "include": globs("Only pages whose path matches one of these globs"),
                "exclude": globs("Leave out pages whose path matches one of these globs"),
                "sample": { "type": "integer", "minimum": 1, "description": "Audit this many pages of each group of alike pages, such as /blog/*" },
                "runs": { "type": "integer", "minimum": 1, "description": "Lighthouse runs per page and form factor; the median counts, and a page that fails on timing gets as many runs once more. Default: 3, or `runs` in rasp.toml" },
                "form_factor": { "type": "string", "enum": ["mobile", "desktop"], "description": "Default: both" },
                "static_only": { "type": "boolean", "description": "Only the static checks of the built HTML, without Chrome", "default": false }
            },
            "additionalProperties": false
        },
        "outputSchema": {
            "type": "object",
            "properties": {
                "passed": { "type": "boolean", "description": "No budget, baseline or static error failed, and every page could be audited" },
                "pages": { "type": "integer" },
                "problems": listed("Most expensive first: audit, title, fix, help, points lost per category, page_count, pages, causes with element, selector, resource, built and source file and line"),
                "worst": listed("The pages with the lowest scores: page, form_factor, scores from 0 to 100"),
                "findings": listed("Budgets that were missed and numbers that got worse than the baseline"),
                "static": listed("Static findings in the built HTML, with file and line"),
                "failed": listed("Pages that could not be audited, with the reason"),
                "notes": { "type": "array", "items": { "type": "string" } },
                "left_out": { "type": "integer", "description": "Pages left out by include, exclude or sample" },
                "omitted": { "type": "integer", "description": "Entries left out of the lists above" }
            },
            "required": ["passed", "pages", "problems", "worst", "findings", "static", "failed", "notes", "left_out", "omitted"]
        },
        "annotations": { "readOnlyHint": false, "destructiveHint": false, "idempotentHint": true, "openWorldHint": true }
    })
}

fn strings(args: &Value, key: &str) -> Result<Vec<String>, ToolError> {
    let wrong = || {
        ToolError(format!(
            "`{key}` must be an array of strings, for example {{\"{key}\": [\"/docs/\"]}}"
        ))
    };
    match args.get(key) {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| item.as_str().map(str::to_owned).ok_or_else(wrong))
            .collect(),
        Some(_) => Err(wrong()),
    }
}

fn text(args: &Value, key: &str) -> Result<Option<String>, ToolError> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(ToolError(format!("`{key}` must be a string"))),
    }
}

fn count(args: &Value, key: &str) -> Result<Option<u64>, ToolError> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => value
            .as_u64()
            .filter(|count| *count > 0)
            .map(Some)
            .ok_or_else(|| ToolError(format!("`{key}` must be a whole number above 0"))),
    }
}

fn target(text: String, root: &std::path::Path) -> Result<String, ToolError> {
    if text.starts_with("http://") || text.starts_with("https://") {
        return Ok(text);
    }
    let dir = root.join(&text).canonicalize().map_err(|_| {
        ToolError(format!(
            "no such folder `{text}` under {}; build the site first, or pass its URL",
            root.display()
        ))
    })?;
    if !dir.starts_with(root) {
        return Err(ToolError(format!(
            "`{text}` is outside the project at {}",
            root.display()
        )));
    }
    Ok(dir.to_string_lossy().into_owned())
}

fn flags(args: &Value, root: &std::path::Path) -> Result<Vec<String>, ToolError> {
    let mut flags = Vec::new();
    for (key, flag) in [
        ("pages", "--page"),
        ("include", "--include"),
        ("exclude", "--exclude"),
    ] {
        for value in strings(args, key)? {
            flags.push(format!("{flag}={value}"));
        }
    }
    for (key, flag) in [("sample", "--sample"), ("runs", "--runs")] {
        if let Some(value) = count(args, key)? {
            flags.push(format!("{flag}={value}"));
        }
    }
    if let Some(value) = text(args, "form_factor")? {
        flags.push(format!("--form-factor={value}"));
    }
    for (key, flag) in [("sitemap", "--sitemap"), ("static_only", "--static-only")] {
        if bool_arg(args, key)? {
            flags.push(flag.to_owned());
        }
    }
    if let Some(value) = text(args, "target")? {
        flags.push("--".to_owned());
        flags.push(target(value, root)?);
    }
    Ok(flags)
}

fn short(value: &mut Value) {
    match value {
        Value::String(text) => *text = shorten(text, TEXT_BUDGET),
        Value::Array(items) => items.iter_mut().for_each(short),
        Value::Object(fields) => fields.values_mut().for_each(short),
        Value::Null | Value::Bool(_) | Value::Number(_) => {}
    }
}

fn first(value: Option<&Value>, most: usize) -> Vec<Value> {
    let mut all = items(value);
    all.truncate(most);
    all
}

fn problem(problem: &Value) -> Value {
    let causes: Vec<Value> = first(problem.get("causes"), MOST_CAUSES)
        .into_iter()
        .map(|mut cause| {
            let examples = first(cause.get("examples"), MOST_CAUSES);
            if let Some(fields) = cause.as_object_mut() {
                drop(fields.insert("examples".to_owned(), json!(examples)));
            }
            cause
        })
        .collect();
    let all = items(problem.get("causes")).len();
    let more = problem
        .get("more_causes")
        .and_then(Value::as_u64)
        .and_then(|more| usize::try_from(more).ok())
        .unwrap_or_default();
    let mut shown = json!({
        "audit": problem.get("audit"),
        "title": problem.get("title"),
        "fix": problem.get("fix"),
        "points": problem.get("points"),
        "page_count": items(problem.get("pages")).len(),
        "pages": first(problem.get("pages"), MOST_PAGES),
        "causes": causes,
        "more_causes": all + more - causes.len(),
    });
    if let (Some(help), Some(fields)) = (problem.get("help"), shown.as_object_mut()) {
        drop(fields.insert("help".to_owned(), help.clone()));
    }
    short(&mut shown);
    shown
}

fn worst(result: &Value) -> Value {
    let scores: serde_json::Map<String, Value> = result
        .pointer("/median/scores")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .filter_map(|(category, score)| {
            Some((
                category.clone(),
                json!((score.as_f64()? * 1000.0).round() / 10.0),
            ))
        })
        .collect();
    json!({
        "page": result.get("target"),
        "form_factor": result.get("form_factor"),
        "scores": scores
    })
}

fn compact(report: &Value) -> Value {
    let results = items(report.get("results"));
    let mut omitted = results.len().saturating_sub(MOST_WORST);
    let mut cut = |key: &str| {
        let (mut kept, left) = limited(items(report.get(key)));
        omitted += left;
        kept.iter_mut().for_each(short);
        kept
    };
    let (findings, statics, failed) = (cut("findings"), cut("static"), cut("failed"));
    let mut notes = first(report.get("notes"), MOST_NOTES);
    notes.iter_mut().for_each(short);
    omitted += items(report.get("notes")).len() - notes.len();
    let problems: Vec<Value> = first(report.get("problems"), MOST_PROBLEMS)
        .iter()
        .map(problem)
        .collect();
    omitted += items(report.get("problems")).len() - problems.len();
    let all_failed = items(report.get("failed"));
    let checked = report
        .get("static_pages")
        .and_then(Value::as_u64)
        .and_then(|pages| usize::try_from(pages).ok())
        .unwrap_or_default();
    let unread = all_failed
        .iter()
        .filter(|failure| failure.get("form_factor").is_none_or(Value::is_null))
        .count();
    let mut pages: Vec<&str> = results
        .iter()
        .chain(&all_failed)
        .filter_map(|result| result.get("target")?.as_str())
        .collect();
    pages.sort_unstable();
    pages.dedup();
    json!({
        "passed": report.get("passed"),
        "pages": pages.len().max(checked + unread),
        "problems": problems,
        "worst": results.iter().take(MOST_WORST).map(worst).collect::<Vec<_>>(),
        "findings": findings,
        "static": statics,
        "failed": failed,
        "notes": notes,
        "left_out": items(report.get("left_out")).len(),
        "omitted": omitted
    })
}

pub(super) fn audit(args: &Value, cancelled: &AtomicBool) -> ToolResult {
    let (root, _) = project()?;
    let failed = |error: std::io::Error| ToolError(format!("cannot start rasp: {error}"));
    let mut command = child::rasp().map_err(failed)?;
    _ = command
        .args(["audit", "web", "--format", "json"])
        .args(flags(args, &root)?)
        .current_dir(&root)
        .env("NO_COLOR", "1")
        .env_remove("GITHUB_STEP_SUMMARY");
    let finished = child::run_unless(&mut command, cancelled)
        .map_err(failed)?
        .ok_or_else(|| ToolError(CANCELLED.to_owned()))?;
    let report: Value = serde_json::from_slice(&finished.stdout).map_err(|_| {
        let stderr = String::from_utf8_lossy(&finished.stderr);
        let said: Vec<&str> = stderr
            .lines()
            .filter(|line| !line.starts_with("rasp audit: "))
            .collect();
        ToolError(format!(
            "rasp audit web failed: {}",
            shorten(said.join("\n").trim(), 2000)
        ))
    })?;
    Ok(compact(&report))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{compact, flags};

    #[test]
    fn arguments_become_flags_and_cannot_be_options() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path().canonicalize().unwrap();
        std::fs::create_dir_all(root.join("--post")).unwrap();
        let given = json!({ "target": "--post", "pages": ["--chrome=/bin/sh"], "sample": 2, "static_only": true });
        assert_eq!(
            flags(&given, &root).unwrap(),
            [
                "--page=--chrome=/bin/sh".to_owned(),
                "--sample=2".to_owned(),
                "--static-only".to_owned(),
                "--".to_owned(),
                root.join("--post").display().to_string()
            ]
        );
        for wrong in [
            json!({ "target": ".." }),
            json!({ "target": "nowhere" }),
            json!({ "pages": "/" }),
            json!({ "sample": 0 }),
            json!({ "sitemap": "yes" }),
        ] {
            assert!(flags(&wrong, &root).is_err(), "{wrong}");
        }
    }

    #[test]
    fn a_large_report_stays_small() {
        let pages: Vec<String> = (0..5000).map(|n| format!("/blog/post-{n}/")).collect();
        let results: Vec<_> = pages
            .iter()
            .map(|page| json!({ "target": page, "form_factor": "mobile", "median": { "scores": { "seo": 0.955 } } }))
            .collect();
        let causes: Vec<_> = (0..50)
            .map(|n| json!({ "element": "x".repeat(5000), "pages": n, "examples": pages }))
            .collect();
        let problems: Vec<_> = (0..60)
            .map(|n| json!({ "audit": format!("a{n}"), "pages": pages, "causes": causes, "more_causes": 3 }))
            .collect();
        let shown = compact(
            &json!({ "passed": false, "results": results, "problems": problems, "left_out": [1, 2] }),
        );
        assert!(shown.to_string().len() < 70_000);
        assert_eq!(shown["pages"], 5000);
        assert_eq!(shown["problems"][0]["page_count"], 5000);
        assert_eq!(shown["problems"][0]["more_causes"], 50);
        assert_eq!(shown["worst"][0]["scores"]["seo"], 95.5);
        assert_eq!(shown["omitted"], 4980 + 35);
        assert_eq!(shown["left_out"], 2);
    }

    #[test]
    fn notes_are_few_and_static_failures_count_as_pages() {
        let notes: Vec<String> = (0..50_000)
            .map(|n| format!("{n} {}", "y".repeat(2000)))
            .collect();
        let shown = compact(&json!({
            "passed": false,
            "results": [],
            "static_pages": 3,
            "failed": [{ "target": "/a/", "url": "http://a.test/a/", "form_factor": null, "message": "answered 500" }],
            "notes": notes
        }));
        assert!(shown.to_string().len() < 10_000, "{shown}");
        assert_eq!(shown["omitted"], 49_990);
        assert_eq!(shown["passed"], false);
        assert_eq!(shown["failed"][0]["message"], "answered 500");
        assert_eq!(shown["pages"], 4);
    }
}
