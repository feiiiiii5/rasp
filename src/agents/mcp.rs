use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Result, anyhow};
use serde_json::{Value, json};

use super::{changed_files, check, context};
use crate::config;
use crate::diagnostic::Severity;
use crate::engine::{self, Plan};
use crate::i18n;
use crate::rules::{self, CATALOG, Meta};

pub(crate) const PROTOCOL_VERSION: &str = "2025-06-18";

const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;

#[derive(Debug)]
struct ToolError(String);

type ToolResult = std::result::Result<Value, ToolError>;

pub(crate) fn serve() -> Result<ExitCode> {
    let stdin = std::io::stdin();
    let mut out = std::io::stdout().lock();
    for line in stdin.lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        if let Some(reply) = respond(&line) {
            serde_json::to_writer(&mut out, &reply)?;
            writeln!(out)?;
            out.flush()?;
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn error(id: &Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

pub(crate) fn respond(line: &str) -> Option<Value> {
    let Ok(message) = serde_json::from_str::<Value>(line) else {
        return Some(error(
            &Value::Null,
            PARSE_ERROR,
            "message is not valid JSON; send one JSON-RPC 2.0 object per line",
        ));
    };
    let id = message.get("id").cloned();
    let Some(method) = message.get("method").and_then(Value::as_str) else {
        return id.map(|id| error(&id, INVALID_REQUEST, "request needs a string `method`"));
    };
    let id = id?;
    let params = message.get("params").cloned().unwrap_or_else(|| json!({}));
    let result = match method {
        "initialize" => Ok(initialize(&params)),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": tools() })),
        "tools/call" => call(&params),
        other => {
            return Some(error(
                &id,
                METHOD_NOT_FOUND,
                &format!(
                    "unknown method `{other}`; supported: initialize, ping, tools/list, tools/call"
                ),
            ));
        }
    };
    Some(match result {
        Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
        Err(message) => error(&id, INVALID_PARAMS, &message),
    })
}

fn initialize(params: &Value) -> Value {
    let requested = params.get("protocolVersion").and_then(Value::as_str);
    json!({
        "protocolVersion": requested.filter(|v| *v == PROTOCOL_VERSION).unwrap_or(PROTOCOL_VERSION),
        "capabilities": { "tools": { "listChanged": false } },
        "serverInfo": { "name": "rasp", "title": "rasp", "version": env!("CARGO_PKG_VERSION") },
        "instructions": "Call `context` first for a repo summary, `check` after editing files, `fix` to apply safe autofixes and `explain` for any rule id."
    })
}

fn diagnostic_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "rule": { "type": "string" },
            "severity": { "type": "string", "enum": ["warn", "error"] },
            "path": { "type": "string" },
            "line": { "type": "integer" },
            "column": { "type": "integer" },
            "end_line": { "type": "integer" },
            "end_column": { "type": "integer" },
            "message": { "type": "string" },
            "source": { "type": "string" },
            "fixable": { "type": "boolean" }
        },
        "required": ["rule", "severity", "path", "line", "column", "message", "fixable"]
    })
}

fn rule_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "id": { "type": "string" },
            "summary": { "type": "string" },
            "recommended": { "type": "string" },
            "strict": { "type": "string" },
            "fixable": { "type": "boolean" }
        },
        "required": ["id", "summary", "recommended", "strict", "fixable"]
    })
}

fn paths_schema() -> Value {
    json!({
        "type": "array",
        "items": { "type": "string" },
        "description": "Files or directories relative to the project root; omit to cover the whole project"
    })
}

fn read_only() -> Value {
    json!({ "readOnlyHint": true, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false })
}

#[expect(clippy::too_many_lines, reason = "one JSON literal lists every tool")]
fn tools() -> Value {
    json!([
        {
            "name": "check",
            "title": "Check files",
            "description": "Run rasp's checks and return diagnostics. Pass `paths` to limit scope or `changed: true` for files changed since HEAD plus untracked files.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "paths": paths_schema(),
                    "changed": { "type": "boolean", "description": "Only files changed since HEAD plus untracked files" }
                },
                "additionalProperties": false
            },
            "outputSchema": {
                "type": "object",
                "properties": {
                    "diagnostics": { "type": "array", "items": diagnostic_schema() },
                    "errors": { "type": "integer" },
                    "warnings": { "type": "integer" },
                    "files_checked": { "type": "integer" }
                },
                "required": ["diagnostics", "errors", "warnings", "files_checked"]
            },
            "annotations": read_only()
        },
        {
            "name": "fix",
            "title": "Apply safe fixes",
            "description": "Apply rasp's safe autofixes and return a unified diff per file. Set `dry_run: true` to preview without writing.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "paths": paths_schema(),
                    "dry_run": { "type": "boolean", "description": "Preview diffs without writing files", "default": false }
                },
                "additionalProperties": false
            },
            "outputSchema": {
                "type": "object",
                "properties": {
                    "dry_run": { "type": "boolean" },
                    "files": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": { "path": { "type": "string" }, "diff": { "type": "string" } },
                            "required": ["path", "diff"]
                        }
                    }
                },
                "required": ["dry_run", "files"]
            },
            "annotations": { "readOnlyHint": false, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false }
        },
        {
            "name": "explain",
            "title": "Explain a rule",
            "description": "Describe one rule: what it flags, its levels in each preset and whether it autofixes.",
            "inputSchema": {
                "type": "object",
                "properties": { "rule": { "type": "string", "description": "Rule id such as `no-em-dash`; call `rules` to list ids" } },
                "required": ["rule"],
                "additionalProperties": false
            },
            "outputSchema": rule_schema(),
            "annotations": read_only()
        },
        {
            "name": "rules",
            "title": "List rules",
            "description": "List every built-in rule with its preset levels and autofix support.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false },
            "outputSchema": {
                "type": "object",
                "properties": { "rules": { "type": "array", "items": rule_schema() } },
                "required": ["rules"]
            },
            "annotations": read_only()
        },
        {
            "name": "context",
            "title": "Project context",
            "description": "Short repo summary: languages by file count, package managers, monorepo markers, rasp.toml settings and top-level directories.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false },
            "outputSchema": {
                "type": "object",
                "properties": {
                    "files": { "type": "integer" },
                    "languages": { "type": "array", "items": { "type": "object", "properties": { "language": { "type": "string" }, "files": { "type": "integer" } } } },
                    "package_managers": { "type": "array", "items": { "type": "string" } },
                    "monorepo": { "type": "array", "items": { "type": "string" } },
                    "config": { "type": "object" },
                    "top_level_dirs": { "type": "array", "items": { "type": "string" } }
                },
                "required": ["files", "languages", "package_managers", "monorepo", "config", "top_level_dirs"]
            },
            "annotations": read_only()
        },
        {
            "name": "i18n_check",
            "title": "Check translations",
            "description": "Verify every locale against the source locale: missing and extra keys, empty values, placeholder, plural, select and markup mismatches, untranslated values, duplicate keys, key naming, and keys used in code but undefined or defined but unused. Returns diagnostics plus per-locale completion.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "locales": { "type": "array", "items": { "type": "string" }, "description": "Only these locales" },
                    "usage": { "type": "boolean", "description": "Scan code for used and unused keys, default true" }
                },
                "additionalProperties": false
            },
            "outputSchema": {
                "type": "object",
                "properties": {
                    "diagnostics": { "type": "array", "items": diagnostic_schema() },
                    "errors": { "type": "integer" },
                    "warnings": { "type": "integer" },
                    "locales": { "type": "array", "items": { "type": "object" } }
                },
                "required": ["diagnostics", "errors", "warnings", "locales"]
            },
            "annotations": read_only()
        },
        {
            "name": "i18n_missing",
            "title": "Missing translations",
            "description": "List the messages that still need a translation, per locale, with the source text and the plural categories each locale needs. Translate them yourself and send the result to `i18n_apply`.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "locales": { "type": "array", "items": { "type": "string" } },
                    "include_untranslated": { "type": "boolean", "description": "Also list values identical to the source" },
                    "limit": { "type": "integer", "description": "Most items to return, default 200" }
                },
                "additionalProperties": false
            },
            "outputSchema": {
                "type": "object",
                "properties": {
                    "items": { "type": "array", "items": { "type": "object" } },
                    "total": { "type": "integer" },
                    "plural_categories": { "type": "object" }
                },
                "required": ["items", "total", "plural_categories"]
            },
            "annotations": read_only()
        },
        {
            "name": "i18n_apply",
            "title": "Write translations",
            "description": "Validate translations against their source messages (placeholders, ICU plural and select branches, tags) and write the valid ones into the locale files. Pass {\"translations\": {\"fr\": {\"home.title\": \"Accueil\"}}} keyed by the `id` values from i18n_missing; plural messages take an object of category to text.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "translations": { "type": "object", "description": "Locale to item id to translation" },
                    "dry_run": { "type": "boolean" }
                },
                "required": ["translations"],
                "additionalProperties": false
            },
            "outputSchema": {
                "type": "object",
                "properties": {
                    "written": { "type": "integer" },
                    "files": { "type": "array", "items": { "type": "string" } },
                    "rejected": { "type": "array", "items": { "type": "object" } },
                    "skipped": { "type": "array", "items": { "type": "object" } }
                },
                "required": ["written", "files", "rejected", "skipped"]
            },
            "annotations": { "readOnlyHint": false, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false }
        }
    ])
}

fn call(params: &Value) -> std::result::Result<Value, String> {
    let Some(name) = params.get("name").and_then(Value::as_str) else {
        return Err("tools/call needs `name`; call tools/list to see the tools".to_owned());
    };
    let args = params
        .get("arguments")
        .cloned()
        .unwrap_or_else(|| json!({}));
    if !args.is_object() {
        return Err("`arguments` must be a JSON object".to_owned());
    }
    let outcome = match name {
        "check" => tool_check(&args),
        "fix" => tool_fix(&args),
        "explain" => tool_explain(&args),
        "rules" => Ok(json!({ "rules": CATALOG.iter().map(rule_json).collect::<Vec<_>>() })),
        "context" => tool_context(),
        "i18n_check" => tool_i18n_check(&args),
        "i18n_missing" => tool_i18n_missing(&args),
        "i18n_apply" => tool_i18n_apply(&args),
        other => {
            return Err(format!(
                "unknown tool `{other}`; available: check, fix, explain, rules, context, i18n_check, i18n_missing, i18n_apply"
            ));
        }
    };
    Ok(match outcome {
        Ok(structured) => {
            let text = serde_json::to_string(&structured).unwrap_or_default();
            json!({ "content": [{ "type": "text", "text": text }], "structuredContent": structured, "isError": false })
        }
        Err(ToolError(message)) => {
            json!({ "content": [{ "type": "text", "text": message }], "isError": true })
        }
    })
}

fn rule_json(meta: &Meta) -> Value {
    json!({
        "id": meta.id,
        "summary": meta.summary,
        "recommended": meta.recommended.label(),
        "strict": meta.strict.label(),
        "fixable": meta.fixable
    })
}

fn fail(error: &anyhow::Error) -> ToolError {
    ToolError(format!("{error:#}"))
}

fn project() -> std::result::Result<(PathBuf, config::Config), ToolError> {
    let cwd = std::env::current_dir().map_err(|e| fail(&anyhow!(e)))?;
    let loaded = config::load(&cwd, None).map_err(|e| {
        ToolError(format!(
            "{e:#}; fix rasp.toml (see `rasp schema`) and call the tool again"
        ))
    })?;
    let root = loaded.root.canonicalize().unwrap_or(loaded.root);
    Ok((root, loaded.config))
}

fn bool_arg(args: &Value, key: &str) -> std::result::Result<bool, ToolError> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(false),
        Some(Value::Bool(value)) => Ok(*value),
        Some(_) => Err(ToolError(format!(
            "`{key}` must be true or false, for example {{\"{key}\": true}}"
        ))),
    }
}

fn path_args(args: &Value, root: &Path) -> std::result::Result<Vec<PathBuf>, ToolError> {
    let items = match args.get("paths") {
        None | Some(Value::Null) => return Ok(Vec::new()),
        Some(Value::Array(items)) => items,
        Some(_) => {
            return Err(ToolError(
                "`paths` must be an array of strings, for example {\"paths\": [\"src\"]}"
                    .to_owned(),
            ));
        }
    };
    items
        .iter()
        .map(|item| {
            let text = item
                .as_str()
                .ok_or_else(|| ToolError("every entry in `paths` must be a string".to_owned()))?;
            root.join(text).canonicalize().map_err(|_| {
                ToolError(format!(
                    "no such path `{text}` under {}; pass paths relative to the project root",
                    root.display()
                ))
            })
        })
        .collect()
}

fn tool_check(args: &Value) -> ToolResult {
    let (root, config) = project()?;
    let paths = path_args(args, &root)?;
    let only = if bool_arg(args, "changed")? {
        Some(changed_files(&root).map_err(|e| {
            ToolError(format!(
                "{e:#}; `changed` needs a git repository, call without it to check everything"
            ))
        })?)
    } else {
        None
    };
    let outcome = check(&root, &config, paths, only, false).map_err(|e| fail(&e))?;
    Ok(json!({
        "diagnostics": outcome.diagnostics,
        "errors": outcome.count(Severity::Error),
        "warnings": outcome.count(Severity::Warn),
        "files_checked": outcome.files_checked
    }))
}

fn tool_fix(args: &Value) -> ToolResult {
    let (root, config) = project()?;
    let paths = path_args(args, &root)?;
    let dry_run = bool_arg(args, "dry_run")?;
    let plan = Plan::new(&config, &[]).map_err(|e| fail(&e))?;
    let files = engine::collect_files(&root, &paths, &config).map_err(|e| fail(&e))?;
    let mut changed = Vec::new();
    for path in files {
        let rel = engine::relative(&root, &path);
        let Some((before, after)) = engine::preview_fix(&path, &rel, &plan) else {
            continue;
        };
        if !dry_run {
            std::fs::write(&path, &after)
                .map_err(|e| ToolError(format!("cannot write {rel}: {e}")))?;
        }
        let diff = similar::TextDiff::from_lines(&before, &after)
            .unified_diff()
            .header(&format!("a/{rel}"), &format!("b/{rel}"))
            .to_string();
        changed.push(json!({ "path": rel, "diff": diff }));
    }
    Ok(json!({ "dry_run": dry_run, "files": changed }))
}

fn tool_explain(args: &Value) -> ToolResult {
    let Some(rule) = args.get("rule").and_then(Value::as_str) else {
        return Err(ToolError(
            "`rule` is required, for example {\"rule\": \"no-em-dash\"}; call `rules` to list ids"
                .to_owned(),
        ));
    };
    rules::meta(rule).map(rule_json).ok_or_else(|| {
        ToolError(format!(
            "unknown rule `{rule}`; call the `rules` tool to list valid ids"
        ))
    })
}

fn string_list(args: &Value, key: &str) -> std::result::Result<Vec<String>, ToolError> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(items)) => items
            .iter()
            .map(|i| {
                i.as_str()
                    .map(str::to_owned)
                    .ok_or_else(|| ToolError(format!("every entry in `{key}` must be a string")))
            })
            .collect(),
        Some(_) => Err(ToolError(format!(
            "`{key}` must be an array of strings, for example {{\"{key}\": [\"fr\"]}}"
        ))),
    }
}

fn i18n_project(args: &Value) -> std::result::Result<(PathBuf, config::Config), ToolError> {
    let (root, mut config) = project()?;
    let locales = string_list(args, "locales")?;
    if !locales.is_empty() {
        config.i18n.locales = locales;
    }
    Ok((root, config))
}

fn tool_i18n_check(args: &Value) -> ToolResult {
    let (root, config) = i18n_project(args)?;
    let usage = match args.get("usage") {
        None | Some(Value::Null) => true,
        Some(_) => bool_arg(args, "usage")?,
    };
    let report = i18n::check::run(&root, &config, usage).map_err(|e| fail(&e))?;
    Ok(json!({
        "diagnostics": report.outcome.diagnostics,
        "errors": report.outcome.count(Severity::Error),
        "warnings": report.outcome.count(Severity::Warn),
        "locales": report.stats
    }))
}

fn tool_i18n_missing(args: &Value) -> ToolResult {
    let (root, config) = i18n_project(args)?;
    let report = i18n::check::run(&root, &config, false).map_err(|e| fail(&e))?;
    let scope = i18n::translate::Scope {
        untranslated: bool_arg(args, "include_untranslated")?,
        fuzzy: true,
    };
    let items = i18n::translate::collect(&report.bundles, &config.i18n, &root, scope);
    let limit = args
        .get("limit")
        .and_then(Value::as_u64)
        .and_then(|n| usize::try_from(n).ok())
        .unwrap_or(200);
    let categories: serde_json::Map<String, Value> = items
        .iter()
        .map(|i| {
            (
                i.locale.clone(),
                json!(i18n::plural::categories(&i.plural_locale)),
            )
        })
        .collect();
    Ok(json!({
        "items": items.iter().take(limit).collect::<Vec<_>>(),
        "total": items.len(),
        "plural_categories": categories
    }))
}

fn tool_i18n_apply(args: &Value) -> ToolResult {
    let (root, config) = project()?;
    let Some(translations) = args.get("translations").filter(|v| v.is_object()) else {
        return Err(ToolError(
            "`translations` is required, for example {\"translations\": {\"fr\": {\"home.title\": \"Accueil\"}}}"
                .to_owned(),
        ));
    };
    let response = serde_json::from_value(translations.clone()).map_err(|_| {
        ToolError(
            "`translations` must map each locale to an object of key to translation".to_owned(),
        )
    })?;
    let report = i18n::check::run(&root, &config, false).map_err(|e| fail(&e))?;
    let scope = i18n::translate::Scope {
        untranslated: true,
        fuzzy: true,
    };
    let items = i18n::translate::collect(&report.bundles, &config.i18n, &root, scope);
    let applied = i18n::translate::apply(
        &items,
        &response,
        config.i18n.separator(),
        bool_arg(args, "dry_run")?,
        &root,
    )
    .map_err(|e| fail(&e))?;
    let mut applied = applied;
    applied.skipped.clear();
    serde_json::to_value(applied).map_err(|e| fail(&anyhow!(e)))
}

fn tool_context() -> ToolResult {
    let (root, config) = project()?;
    let summary = context::gather(&root, &config).map_err(|e| fail(&e))?;
    serde_json::to_value(summary).map_err(|e| fail(&anyhow!(e)))
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::respond;

    fn reply(line: &str) -> Value {
        respond(line).unwrap()
    }

    #[test]
    fn initialize_reports_protocol_and_tools_capability() {
        let value = reply(
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#,
        );
        assert_eq!(value["result"]["protocolVersion"], "2025-06-18", "{value}");
        assert!(
            value["result"]["capabilities"]["tools"].is_object(),
            "{value}"
        );
    }

    #[test]
    fn notifications_get_no_reply() {
        assert!(
            respond(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#).is_none(),
            "notification"
        );
    }

    #[test]
    fn every_tool_has_schemas_and_annotations() {
        let value = reply(r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#);
        let tools = value["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 8, "tool count");
        for tool in tools {
            assert!(tool["inputSchema"].is_object(), "{tool}");
            assert!(tool["outputSchema"].is_object(), "{tool}");
            assert!(tool["annotations"]["readOnlyHint"].is_boolean(), "{tool}");
        }
    }

    #[test]
    fn bad_input_explains_the_fix() {
        let value = reply(
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"explain","arguments":{"rule":"nope"}}}"#,
        );
        assert_eq!(value["result"]["isError"], true, "{value}");
        let text = value["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("`rules` tool"), "{text}");
        let value = reply(r#"{"jsonrpc":"2.0","id":4,"method":"nope"}"#);
        assert_eq!(value["error"]["code"], -32601, "{value}");
        let value = reply("not json");
        assert_eq!(value["error"]["code"], -32700, "{value}");
    }

    #[test]
    fn explain_returns_structured_rule() {
        let value = reply(
            r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"explain","arguments":{"rule":"no-em-dash"}}}"#,
        );
        assert_eq!(
            value["result"]["structuredContent"]["id"], "no-em-dash",
            "{value}"
        );
        assert_eq!(value["result"]["isError"], false, "{value}");
    }
}
