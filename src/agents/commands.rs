use std::path::{Path, PathBuf};
use std::sync::PoisonError;
use std::sync::atomic::AtomicBool;

use serde_json::{Value, json};

use super::mcp::{
    CANCELLED, FILES, ToolError, ToolResult, bool_arg, diagnostic_schema, limited, path_args,
    paths_schema, project, read_only, shorten,
};
use crate::{child, engine};

const DIFF_BUDGET: usize = 20_000;

pub(super) fn tools() -> Vec<Value> {
    let changed = json!({ "type": "boolean", "description": "Only files changed since HEAD plus untracked files" });
    let writes = json!({ "readOnlyHint": false, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false });
    let findings = json!({
        "type": "object",
        "properties": {
            "diagnostics": { "type": "array", "items": diagnostic_schema() },
            "omitted": { "type": "integer", "description": "Findings left out of `diagnostics`; pass fewer paths to see them" },
            "errors": { "type": "integer" },
            "warnings": { "type": "integer" },
            "files_checked": { "type": "integer" },
            "fixed": { "type": "integer", "description": "Fixes written to files" },
            "failed": { "type": "array", "items": {}, "description": "Files or tools that could not run; these files were not checked" }
        },
        "required": ["diagnostics", "omitted", "errors", "warnings", "files_checked", "fixed", "failed"]
    });
    vec![
        json!({
            "name": "lint",
            "title": "Lint files",
            "description": "Run the language linters: ruff for Python, oxlint for JavaScript and TypeScript, and the official tool for other languages. Set `fix: true` to apply safe fixes and report what is left.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "paths": paths_schema(),
                    "changed": changed,
                    "fix": { "type": "boolean", "description": "Write safe fixes to the files", "default": false }
                },
                "additionalProperties": false
            },
            "outputSchema": findings,
            "annotations": writes
        }),
        json!({
            "name": "format",
            "title": "Format files",
            "description": "Format files in place in the project's own style and list the files that changed. Set `dry_run: true` to get the diff without writing.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "paths": paths_schema(),
                    "changed": changed,
                    "dry_run": { "type": "boolean", "description": "Return the diff without writing files", "default": false }
                },
                "additionalProperties": false
            },
            "outputSchema": {
                "type": "object",
                "properties": {
                    "dry_run": { "type": "boolean" },
                    "files": { "type": "array", "items": { "type": "string" }, "description": "Files that were formatted, or would be with `dry_run`" },
                    "omitted": { "type": "integer", "description": "Files left out of `files`" },
                    "failed": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": { "path": { "type": "string" }, "message": { "type": "string" } },
                            "required": ["path", "message"]
                        }
                    },
                    "diff": { "type": "string", "description": "Only with `dry_run`" }
                },
                "required": ["dry_run", "files", "omitted", "failed"]
            },
            "annotations": writes
        }),
        json!({
            "name": "spell",
            "title": "Check spelling",
            "description": "Find misspelled words in code and prose. Set `fix: true` to write the unambiguous corrections.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "paths": paths_schema(),
                    "changed": changed,
                    "fix": { "type": "boolean", "description": "Write corrections to the files", "default": false }
                },
                "additionalProperties": false
            },
            "outputSchema": findings,
            "annotations": writes
        }),
        json!({
            "name": "deadcode",
            "title": "Find dead code",
            "description": "List unused files, exports, functions and dependencies in JavaScript, TypeScript, Python and Rust. Nothing is removed; check each one before you delete it.",
            "inputSchema": {
                "type": "object",
                "properties": { "paths": paths_schema() },
                "additionalProperties": false
            },
            "outputSchema": {
                "type": "object",
                "properties": {
                    "unused": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "path": { "type": "string" },
                                "line": { "type": "integer" },
                                "kind": { "type": "string" },
                                "name": { "type": "string" },
                                "confidence": { "type": "integer", "description": "Python only, 0 to 100" }
                            },
                            "required": ["path", "kind", "name"]
                        }
                    },
                    "omitted": { "type": "integer", "description": "Entries left out of `unused`" }
                },
                "required": ["unused", "omitted"]
            },
            "annotations": read_only()
        }),
    ]
}

struct Runner<'a> {
    root: PathBuf,
    scope: Vec<String>,
    cancelled: &'a AtomicBool,
}

impl<'a> Runner<'a> {
    fn new(args: &Value, cancelled: &'a AtomicBool) -> Result<Self, ToolError> {
        let (root, _) = project()?;
        let mut scope = Vec::new();
        if bool_arg(args, "changed")? {
            scope.push("--changed".to_owned());
        }
        for path in path_args(args, &root)? {
            let inside = path.strip_prefix(&root).unwrap_or(&path);
            scope.push(Path::new(".").join(inside).to_string_lossy().into_owned());
        }
        Ok(Self {
            root,
            scope,
            cancelled,
        })
    }

    fn run(&self, args: &[&str], writes: bool) -> Result<child::Finished, ToolError> {
        let failed = |error: std::io::Error| ToolError(format!("cannot start rasp: {error}"));
        let mut command = child::rasp().map_err(failed)?;
        _ = command
            .args(args)
            .args(&self.scope)
            .current_dir(&self.root)
            .env("NO_COLOR", "1");
        let never = AtomicBool::new(false);
        let cancelled = if writes { &never } else { self.cancelled };
        child::run_unless(&mut command, cancelled)
            .map_err(failed)?
            .ok_or_else(|| ToolError(CANCELLED.to_owned()))
    }

    fn json(&self, args: &[&str], writes: bool) -> Result<Value, ToolError> {
        let finished = self.run(args, writes)?;
        if finished.status.success() && finished.stdout.trim_ascii().is_empty() {
            return Ok(json!({}));
        }
        serde_json::from_slice(&finished.stdout).map_err(|_| {
            let stderr = String::from_utf8_lossy(&finished.stderr);
            let reason = if stderr.trim().is_empty() {
                finished.status.to_string()
            } else {
                shorten(stderr.trim(), 2000)
            };
            ToolError(format!("rasp {} failed: {reason}", args.join(" ")))
        })
    }
}

pub(super) fn findings(command: &str, args: &Value, cancelled: &AtomicBool) -> ToolResult {
    let fix = bool_arg(args, "fix")?;
    let runner = Runner::new(args, cancelled)?;
    let format = if command == "lint" {
        "--output-format"
    } else {
        "--format"
    };
    let report = if fix {
        let _writing = FILES.write().unwrap_or_else(PoisonError::into_inner);
        runner.json(&[command, "--fix", format, "json"], true)?
    } else {
        let _reading = FILES.read().unwrap_or_else(PoisonError::into_inner);
        runner.json(&[command, format, "json"], false)?
    };
    let count = |pointer: &str| report.pointer(pointer).cloned().unwrap_or_else(|| json!(0));
    let (diagnostics, omitted) = limited(items(report.get("diagnostics")));
    Ok(json!({
        "diagnostics": diagnostics,
        "omitted": omitted,
        "errors": count("/summary/errors"),
        "warnings": count("/summary/warnings"),
        "files_checked": count("/filesChecked"),
        "fixed": count("/summary/fixesApplied"),
        "failed": items(report.get("failed"))
    }))
}

pub(super) fn format(args: &Value, cancelled: &AtomicBool) -> ToolResult {
    let dry_run = bool_arg(args, "dry_run")?;
    let runner = Runner::new(args, cancelled)?;
    let _writing = FILES.write().unwrap_or_else(PoisonError::into_inner);
    let report = runner.json(&["fmt", "--check", "--output-format", "json"], false)?;
    let mut files: Vec<String> = Vec::new();
    let mut failed = Vec::new();
    for entry in items(Some(&report)) {
        let text = |key: &str| entry.get(key).and_then(Value::as_str).unwrap_or_default();
        let path = engine::relative(&runner.root, Path::new(text("filename")));
        if text("code") != "unformatted" {
            failed.push(json!({ "path": path, "message": text("message") }));
        } else if !files.contains(&path) {
            files.push(path);
        }
    }
    let mut result = json!({ "dry_run": dry_run, "failed": failed });
    if dry_run {
        let printed = runner.run(&["fmt", "--diff"], false)?;
        let diff: String = String::from_utf8_lossy(&printed.stdout)
            .split_inclusive('\n')
            .filter(|line| line.starts_with([' ', '+', '-', '@', '\\']))
            .collect();
        let diff = shorten(&diff, DIFF_BUDGET);
        if let Some(result) = result.as_object_mut() {
            drop(result.insert("diff".to_owned(), json!(diff)));
        }
    } else if !files.is_empty() {
        drop(runner.run(&["fmt", "--log-level", "error"], true)?);
    }
    let (files, omitted) = limited(files.into_iter().map(Value::String).collect());
    if let Some(result) = result.as_object_mut() {
        drop(result.insert("files".to_owned(), json!(files)));
        drop(result.insert("omitted".to_owned(), json!(omitted)));
    }
    Ok(result)
}

pub(super) fn deadcode(args: &Value, cancelled: &AtomicBool) -> ToolResult {
    let runner = Runner::new(args, cancelled)?;
    let _reading = FILES.read().unwrap_or_else(PoisonError::into_inner);
    let report = runner.json(&["deadcode", "--reporter", "json"], false)?;
    let mut unused = Vec::new();
    for issue in items(report.pointer("/js/issues")) {
        for (kind, entries) in issue.as_object().into_iter().flatten() {
            for entry in entries.as_array().into_iter().flatten() {
                let group = entry
                    .as_array()
                    .map_or_else(|| std::slice::from_ref(entry), Vec::as_slice);
                for entry in group {
                    unused.push(unused_entry(
                        issue.get("file"),
                        Some(&Value::String(kind.clone())),
                        entry,
                    ));
                }
            }
        }
    }
    for language in ["python", "rust"] {
        for entry in items(report.get(language)) {
            unused.push(unused_entry(entry.get("file"), entry.get("kind"), &entry));
        }
    }
    let (unused, omitted) = limited(unused);
    Ok(json!({ "unused": unused, "omitted": omitted }))
}

fn unused_entry(path: Option<&Value>, kind: Option<&Value>, entry: &Value) -> Value {
    let fields = [
        ("path", path),
        ("line", entry.get("line")),
        ("kind", kind),
        ("name", entry.get("name")),
        ("confidence", entry.get("confidence")),
    ];
    fields
        .into_iter()
        .filter_map(|(key, value)| Some((key.to_owned(), value.filter(|v| !v.is_null())?.clone())))
        .collect::<serde_json::Map<_, _>>()
        .into()
}

pub(super) fn items(value: Option<&Value>) -> Vec<Value> {
    value.and_then(Value::as_array).cloned().unwrap_or_default()
}
