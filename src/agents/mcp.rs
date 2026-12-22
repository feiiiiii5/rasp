use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{PoisonError, RwLock};

use anyhow::anyhow;
use serde_json::{Value, json};

use super::{audit, changed_files, check, commands, context};
use crate::config;
use crate::diagnostic::Severity;
use crate::engine::{self, Plan};
use crate::i18n;
use crate::rules::{self, CATALOG, Meta};

pub(super) const INSTRUCTIONS: &str = "Call `context` first for a repo summary. After editing, call `format`, `check` and `lint` with the paths you changed, and `fix` for safe autofixes. `spell`, `deadcode` and `audit` (Lighthouse on every page of a built site) are for when you need them, `explain` is for any rule id.";
pub(super) const METHODS: &str = "tools/list, tools/call, resources/list, resources/templates/list, resources/read, prompts/list, prompts/get";

const MOST_ITEMS: usize = 50;
const MESSAGE_BUDGET: usize = 300;
const FIX_DIFF_BUDGET: usize = 20_000;

pub(super) const CANCELLED: &str = "the call was cancelled";

pub(super) static FILES: RwLock<()> = RwLock::new(());

pub(super) type Answer = Option<Result<Value, String>>;

#[derive(Debug)]
pub(super) struct ToolError(pub(super) String);

pub(super) type ToolResult = Result<Value, ToolError>;

pub(super) fn answer(method: &str, params: &Value, cancelled: &AtomicBool) -> Answer {
    Some(match method {
        "tools/list" => Ok(json!({ "tools": every_tool() })),
        "tools/call" => call(params, cancelled),
        "resources/list" => Ok(json!({ "resources": resources() })),
        "resources/templates/list" => Ok(json!({ "resourceTemplates": resource_templates() })),
        "resources/read" => read_resource(params),
        "prompts/list" => Ok(json!({ "prompts": prompts() })),
        "prompts/get" => get_prompt(params),
        _ => return None,
    })
}

pub(super) fn diagnostic_schema() -> Value {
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

pub(super) fn paths_schema() -> Value {
    json!({
        "type": "array",
        "items": { "type": "string" },
        "description": "Files or directories relative to the project root; omit to cover the whole project"
    })
}

pub(super) fn read_only() -> Value {
    json!({ "readOnlyHint": true, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false })
}

fn every_tool() -> Vec<Value> {
    let Value::Array(mut listed) = tools() else {
        return Vec::new();
    };
    drop(listed.splice(1..1, commands::tools().into_iter().chain([audit::tool()])));
    listed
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
                    "omitted": { "type": "integer", "description": "Findings left out of `diagnostics`; pass fewer paths to see them" },
                    "errors": { "type": "integer" },
                    "warnings": { "type": "integer" },
                    "files_checked": { "type": "integer" }
                },
                "required": ["diagnostics", "omitted", "errors", "warnings", "files_checked"]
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
                    },
                    "omitted": { "type": "integer", "description": "Files left out of `files`" }
                },
                "required": ["dry_run", "files", "omitted"]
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

fn call(params: &Value, cancelled: &AtomicBool) -> Result<Value, String> {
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
        "fix" => tool_fix(&args, cancelled),
        "lint" | "spell" => commands::findings(name, &args, cancelled),
        "format" => commands::format(&args, cancelled),
        "deadcode" => commands::deadcode(&args, cancelled),
        "audit" => audit::audit(&args, cancelled),
        "explain" => tool_explain(&args),
        "rules" => Ok(json!({ "rules": CATALOG.iter().map(rule_json).collect::<Vec<_>>() })),
        "context" => tool_context(),
        "i18n_check" => tool_i18n_check(&args),
        "i18n_missing" => tool_i18n_missing(&args),
        "i18n_apply" => tool_i18n_apply(&args, cancelled),
        other => {
            return Err(format!(
                "unknown tool `{other}`; available: check, lint, format, spell, deadcode, audit, fix, explain, rules, context, i18n_check, i18n_missing, i18n_apply"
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

pub(super) fn project() -> Result<(PathBuf, config::Config), ToolError> {
    let cwd = std::env::current_dir().map_err(|e| fail(&anyhow!(e)))?;
    let loaded = config::load(&cwd, None).map_err(|e| {
        ToolError(format!(
            "{e:#}; fix rasp.toml (see `rasp schema`) and call the tool again"
        ))
    })?;
    let root = loaded.root.canonicalize().unwrap_or(loaded.root);
    Ok((root, loaded.config))
}

pub(super) fn shorten(text: &str, budget: usize) -> String {
    let end = text.floor_char_boundary(budget);
    let (kept, cut) = text.split_at(end);
    if cut.is_empty() {
        return text.to_owned();
    }
    format!("{kept}\n[{} more bytes left out]", cut.len())
}

pub(super) fn limited(mut found: Vec<Value>) -> (Vec<Value>, usize) {
    found.sort_by_key(|item| item.get("severity").and_then(Value::as_str) == Some("warn"));
    let omitted = found.len().saturating_sub(MOST_ITEMS);
    found.truncate(MOST_ITEMS);
    for item in &mut found {
        for key in ["message", "source"] {
            if let Some(Value::String(text)) = item.get_mut(key) {
                *text = shorten(text, MESSAGE_BUDGET);
            }
        }
    }
    (found, omitted)
}

pub(super) fn bool_arg(args: &Value, key: &str) -> Result<bool, ToolError> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(false),
        Some(Value::Bool(value)) => Ok(*value),
        Some(_) => Err(ToolError(format!(
            "`{key}` must be true or false, for example {{\"{key}\": true}}"
        ))),
    }
}

pub(super) fn path_args(args: &Value, root: &Path) -> Result<Vec<PathBuf>, ToolError> {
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
            let path = root.join(text).canonicalize().map_err(|_| {
                ToolError(format!(
                    "no such path `{text}` under {}; pass paths relative to the project root",
                    root.display()
                ))
            })?;
            if !path.starts_with(root) {
                return Err(ToolError(format!(
                    "`{text}` is outside the project at {}",
                    root.display()
                )));
            }
            Ok(path)
        })
        .collect()
}

fn tool_check(args: &Value) -> ToolResult {
    let _reading = FILES.read().unwrap_or_else(PoisonError::into_inner);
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
    let found = outcome
        .diagnostics
        .iter()
        .map(serde_json::to_value)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| fail(&anyhow!(e)))?;
    let (diagnostics, omitted) = limited(found);
    Ok(json!({
        "diagnostics": diagnostics,
        "omitted": omitted,
        "errors": outcome.count(Severity::Error),
        "warnings": outcome.count(Severity::Warn),
        "files_checked": outcome.files_checked
    }))
}

fn tool_fix(args: &Value, cancelled: &AtomicBool) -> ToolResult {
    let (root, config) = project()?;
    let paths = path_args(args, &root)?;
    let dry_run = bool_arg(args, "dry_run")?;
    let plan = Plan::new(&config, &[]).map_err(|e| fail(&e))?;
    let files = engine::collect_files(&root, &paths, &config).map_err(|e| fail(&e))?;
    let _writing = FILES.write().unwrap_or_else(PoisonError::into_inner);
    let mut changed = Vec::new();
    let mut left = FIX_DIFF_BUDGET;
    for path in files {
        if cancelled.load(Ordering::Acquire) {
            return Err(ToolError(CANCELLED.to_owned()));
        }
        let rel = engine::relative(&root, &path);
        let Some((before, after)) = engine::preview_fix(&path, &rel, &plan) else {
            continue;
        };
        if !dry_run {
            crate::write::replace(&path, &after)
                .map_err(|e| ToolError(format!("cannot write {rel}: {e}")))?;
        }
        let diff = similar::TextDiff::from_lines(&before, &after)
            .unified_diff()
            .header(&format!("a/{rel}"), &format!("b/{rel}"))
            .to_string();
        let diff = shorten(&diff, left);
        left = left.saturating_sub(diff.len());
        changed.push(json!({ "path": rel, "diff": diff }));
    }
    let (changed, omitted) = limited(changed);
    Ok(json!({ "dry_run": dry_run, "files": changed, "omitted": omitted }))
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

fn string_list(args: &Value, key: &str) -> Result<Vec<String>, ToolError> {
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

fn i18n_project(args: &Value) -> Result<(PathBuf, config::Config), ToolError> {
    let (root, mut config) = project()?;
    let locales = string_list(args, "locales")?;
    if !locales.is_empty() {
        config.i18n.locales = locales;
    }
    Ok((root, config))
}

fn tool_i18n_check(args: &Value) -> ToolResult {
    let _reading = FILES.read().unwrap_or_else(PoisonError::into_inner);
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
    let _reading = FILES.read().unwrap_or_else(PoisonError::into_inner);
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

fn tool_i18n_apply(args: &Value, cancelled: &AtomicBool) -> ToolResult {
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
    let dry_run = bool_arg(args, "dry_run")?;
    let _writing = FILES.write().unwrap_or_else(PoisonError::into_inner);
    let report = i18n::check::run(&root, &config, false).map_err(|e| fail(&e))?;
    let scope = i18n::translate::Scope {
        untranslated: true,
        fuzzy: true,
    };
    let items = i18n::translate::collect(&report.bundles, &config.i18n, &root, scope);
    if cancelled.load(Ordering::Acquire) {
        return Err(ToolError(CANCELLED.to_owned()));
    }
    let applied =
        i18n::translate::apply(&items, &response, config.i18n.separator(), dry_run, &root)
            .map_err(|e| fail(&e))?;
    let mut applied = applied;
    applied.skipped.clear();
    serde_json::to_value(applied).map_err(|e| fail(&anyhow!(e)))
}

fn resources() -> Value {
    json!([
        { "uri": "rasp://rules", "name": "rules", "title": "rasp rules", "description": "Every rule with its summary, preset levels and whether it autofixes", "mimeType": "application/json" },
        { "uri": "rasp://config", "name": "config", "title": "rasp.toml", "description": "The rasp.toml that applies to this project, or a note that defaults apply", "mimeType": "application/toml" },
        { "uri": "rasp://context", "name": "context", "title": "Project context", "description": "Languages, package managers, monorepo layout and rasp settings for this project", "mimeType": "text/plain" },
        { "uri": "rasp://skill", "name": "skill", "title": "rasp skill", "description": "How to use rasp while editing code, as a skill document", "mimeType": "text/markdown" }
    ])
}

fn resource_templates() -> Value {
    json!([
        { "uriTemplate": "rasp://rules/{id}", "name": "rule", "title": "One rasp rule", "description": "What one rule checks, its levels and how to configure or suppress it", "mimeType": "text/markdown" }
    ])
}

pub(crate) fn rule_text(meta: &Meta) -> String {
    format!(
        "# {id}\n\n{summary}\n\nrecommended preset: {recommended}\nstrict preset: {strict}\nautofix: {fix}\n\nConfigure in rasp.toml:\n\n```toml\n[rules]\n{id} = \"error\"\n```\n\nSuppress one line with a `rasp-ignore {id}` comment.\n",
        id = meta.id,
        summary = meta.summary,
        recommended = meta.recommended.label(),
        strict = meta.strict.label(),
        fix = if meta.fixable { "yes" } else { "no" }
    )
}

fn config_text() -> Result<String, String> {
    let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
    let loaded = config::load(&cwd, None).map_err(|e| format!("{e:#}"))?;
    let file = config::FILE_NAMES
        .iter()
        .map(|name| loaded.root.join(name))
        .find(|path| path.is_file());
    Ok(match file {
        Some(path) => std::fs::read_to_string(&path).map_err(|e| e.to_string())?,
        None => "# no rasp.toml in this project; the recommended preset applies\n".to_owned(),
    })
}

fn read_resource(params: &Value) -> Result<Value, String> {
    let Some(uri) = params.get("uri").and_then(Value::as_str) else {
        return Err("resources/read needs `uri`; call resources/list to see them".to_owned());
    };
    let (mime, text) = match uri {
        "rasp://rules" => (
            "application/json",
            serde_json::to_string(&CATALOG.iter().map(rule_json).collect::<Vec<_>>())
                .map_err(|e| e.to_string())?,
        ),
        "rasp://config" => ("application/toml", config_text()?),
        "rasp://context" => {
            let (root, config) = project().map_err(|ToolError(m)| m)?;
            let summary = context::gather(&root, &config).map_err(|e| format!("{e:#}"))?;
            ("text/plain", context::render(&summary))
        }
        "rasp://skill" => ("text/markdown", super::parts::SKILL.to_owned()),
        other => {
            let meta = other
                .strip_prefix("rasp://rules/")
                .and_then(rules::meta)
                .ok_or_else(|| {
                    format!("unknown resource `{other}`; call resources/list and resources/templates/list")
                })?;
            ("text/markdown", rule_text(meta))
        }
    };
    Ok(json!({ "contents": [{ "uri": uri, "mimeType": mime, "text": text }] }))
}

fn prompts() -> Value {
    json!([
        {
            "name": "fix-findings",
            "title": "Fix rasp findings",
            "description": "Check the project, or the given paths, and ask the agent to fix every error rasp reports",
            "arguments": [{ "name": "paths", "description": "Space separated files or directories, defaults to files changed since HEAD", "required": false }]
        },
        {
            "name": "explain-rule",
            "title": "Explain a rasp rule",
            "description": "Explain what one rule checks and how to fix or configure it",
            "arguments": [{ "name": "rule", "description": "Rule id, for example no-em-dash", "required": true }]
        },
        {
            "name": "setup-rasp",
            "title": "Set up rasp",
            "description": "Walk through adding rasp.toml, agent hooks and CI to this project",
            "arguments": []
        }
    ])
}

fn prompt_reply(description: &str, text: &str) -> Value {
    json!({
        "description": description,
        "messages": [{ "role": "user", "content": { "type": "text", "text": text } }]
    })
}

fn get_prompt(params: &Value) -> Result<Value, String> {
    let Some(name) = params.get("name").and_then(Value::as_str) else {
        return Err("prompts/get needs `name`; call prompts/list to see them".to_owned());
    };
    let args = params
        .get("arguments")
        .cloned()
        .unwrap_or_else(|| json!({}));
    match name {
        "fix-findings" => {
            let (root, config) = project().map_err(|ToolError(m)| m)?;
            let paths = args
                .get("paths")
                .and_then(Value::as_str)
                .map(|text| {
                    text.split_whitespace()
                        .map(|p| {
                            root.join(p)
                                .canonicalize()
                                .map_err(|_| format!("no such path `{p}`"))
                        })
                        .collect::<Result<Vec<_>, _>>()
                })
                .transpose()?;
            let only = if paths.is_none() {
                changed_files(&root).ok()
            } else {
                None
            };
            let outcome = check(&root, &config, paths.unwrap_or_default(), only, false)
                .map_err(|e| format!("{e:#}"))?;
            let found = super::errors(&outcome);
            let text = if found.is_empty() {
                "rasp reports no errors. Run `rasp check` again after your next edit.".to_owned()
            } else {
                format!(
                    "rasp found {} error(s). Fix each one in the code, use `rasp explain <rule>` when a rule is unclear, then run `rasp check` again until it is clean:\n\n{}",
                    found.len(),
                    super::report(&found)
                )
            };
            Ok(prompt_reply("Fix rasp findings", &text))
        }
        "explain-rule" => {
            let Some(rule) = args.get("rule").and_then(Value::as_str) else {
                return Err(
                    "`rule` argument is required, for example {\"rule\": \"no-em-dash\"}"
                        .to_owned(),
                );
            };
            let meta = rules::meta(rule)
                .ok_or_else(|| format!("unknown rule `{rule}`; read rasp://rules for valid ids"))?;
            Ok(prompt_reply(
                "Explain a rasp rule",
                &format!(
                    "Explain this rasp rule to me, show an example that breaks it and how to fix it:\n\n{}",
                    rule_text(meta)
                ),
            ))
        }
        "setup-rasp" => Ok(prompt_reply(
            "Set up rasp",
            "Set up rasp in this project: run `rasp init --agents` to wire hooks and MCP for the coding agents in use, add a rasp.toml with the rules this codebase needs (see `rasp rules` and `rasp schema`), run `rasp check --fix`, fix what remains, and add CI with `rasp init --ci github`.",
        )),
        other => Err(format!(
            "unknown prompt `{other}`; available: fix-findings, explain-rule, setup-rasp"
        )),
    }
}

fn tool_context() -> ToolResult {
    let _reading = FILES.read().unwrap_or_else(PoisonError::into_inner);
    let (root, config) = project()?;
    let summary = context::gather(&root, &config).map_err(|e| fail(&e))?;
    serde_json::to_value(summary).map_err(|e| fail(&anyhow!(e)))
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicBool;

    use serde_json::Value;

    use crate::agents::mcp_server;

    fn respond(line: &str) -> Option<Value> {
        let message = serde_json::from_str(line).unwrap();
        mcp_server::respond(&message, &AtomicBool::new(false))
    }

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
        assert_eq!(tools.len(), 13, "tool count");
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
    }

    #[test]
    fn initialize_advertises_resources_and_prompts() {
        let value = reply(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#);
        assert!(
            value["result"]["capabilities"]["resources"].is_object(),
            "{value}"
        );
        assert!(
            value["result"]["capabilities"]["prompts"].is_object(),
            "{value}"
        );
    }

    #[test]
    fn resources_list_and_read() {
        let value = reply(r#"{"jsonrpc":"2.0","id":1,"method":"resources/list"}"#);
        let uris: Vec<_> = value["result"]["resources"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["uri"].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(
            uris,
            [
                "rasp://rules",
                "rasp://config",
                "rasp://context",
                "rasp://skill"
            ],
            "uris"
        );
        let value = reply(r#"{"jsonrpc":"2.0","id":2,"method":"resources/templates/list"}"#);
        assert_eq!(
            value["result"]["resourceTemplates"][0]["uriTemplate"], "rasp://rules/{id}",
            "{value}"
        );
        let value = reply(
            r#"{"jsonrpc":"2.0","id":3,"method":"resources/read","params":{"uri":"rasp://rules"}}"#,
        );
        let rules: Value =
            serde_json::from_str(value["result"]["contents"][0]["text"].as_str().unwrap()).unwrap();
        assert!(
            rules
                .as_array()
                .unwrap()
                .iter()
                .any(|r| r["id"] == "no-em-dash"),
            "catalog"
        );
        let value = reply(
            r#"{"jsonrpc":"2.0","id":4,"method":"resources/read","params":{"uri":"rasp://rules/no-em-dash"}}"#,
        );
        let text = value["result"]["contents"][0]["text"].as_str().unwrap();
        assert!(text.starts_with("# no-em-dash\n"), "{text}");
        let value = reply(
            r#"{"jsonrpc":"2.0","id":5,"method":"resources/read","params":{"uri":"rasp://skill"}}"#,
        );
        assert!(
            value["result"]["contents"][0]["text"]
                .as_str()
                .unwrap()
                .starts_with("---\nname: rasp\n"),
            "{value}"
        );
        let value = reply(
            r#"{"jsonrpc":"2.0","id":6,"method":"resources/read","params":{"uri":"rasp://nope"}}"#,
        );
        assert_eq!(value["error"]["code"], -32602, "{value}");
    }

    #[test]
    fn prompts_list_and_get() {
        let value = reply(r#"{"jsonrpc":"2.0","id":1,"method":"prompts/list"}"#);
        assert_eq!(
            value["result"]["prompts"].as_array().unwrap().len(),
            3,
            "{value}"
        );
        let value = reply(
            r#"{"jsonrpc":"2.0","id":2,"method":"prompts/get","params":{"name":"explain-rule","arguments":{"rule":"no-em-dash"}}}"#,
        );
        let message = &value["result"]["messages"][0];
        assert_eq!(message["role"], "user", "{value}");
        assert!(
            message["content"]["text"]
                .as_str()
                .unwrap()
                .contains("# no-em-dash"),
            "{value}"
        );
        let value = reply(
            r#"{"jsonrpc":"2.0","id":3,"method":"prompts/get","params":{"name":"explain-rule","arguments":{}}}"#,
        );
        assert_eq!(value["error"]["code"], -32602, "{value}");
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
