use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context as _, Result};
use clap::ValueEnum;
use serde_json::{Value, json};

use super::{changed_files, check, context, errors, report};
use crate::config;

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(crate) enum Agent {
    Claude,
    Codex,
    Cursor,
    Gemini,
    Windsurf,
    Cline,
    Copilot,
    Qwen,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(crate) enum Event {
    PostTool,
    Stop,
    SessionStart,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Reply {
    pub(crate) stdout: String,
    pub(crate) stderr: String,
    pub(crate) code: u8,
}

pub(crate) fn run(agent: Agent, event: Event) -> Result<ExitCode> {
    let mut input = String::new();
    _ = std::io::stdin()
        .read_to_string(&mut input)
        .context("cannot read hook payload from stdin")?;
    let payload: Value = if input.trim().is_empty() {
        json!({})
    } else {
        serde_json::from_str(&input)
            .context("hook payload on stdin is not valid JSON; the agent pipes it automatically")?
    };
    let cwd = match working_dir(&payload) {
        Some(dir) => dir,
        None => std::env::current_dir()?,
    };
    let findings = match event {
        Event::PostTool => post_tool(&cwd, &edited_files(&payload))?,
        Event::Stop if stop_active(&payload) => None,
        Event::Stop => stop(&cwd)?,
        Event::SessionStart => Some(session_start(&cwd)?),
    };
    let reply = respond(agent, event, findings.as_deref());
    std::io::stdout()
        .lock()
        .write_all(reply.stdout.as_bytes())?;
    std::io::stderr()
        .lock()
        .write_all(reply.stderr.as_bytes())?;
    Ok(ExitCode::from(reply.code))
}

fn working_dir(payload: &Value) -> Option<PathBuf> {
    payload
        .get("cwd")
        .and_then(Value::as_str)
        .or_else(|| first_string(payload.get("workspace_roots")))
        .or_else(|| first_string(payload.get("workspaceRoots")))
        .map(PathBuf::from)
}

fn first_string(value: Option<&Value>) -> Option<&str> {
    value?.as_array()?.first()?.as_str()
}

fn stop_active(payload: &Value) -> bool {
    payload.get("stop_hook_active").and_then(Value::as_bool) == Some(true)
        || payload.get("stopHookActive").and_then(Value::as_bool) == Some(true)
        || payload
            .get("loop_count")
            .and_then(Value::as_u64)
            .is_some_and(|count| count > 0)
}

const PATH_KEYS: [&str; 5] = ["file_path", "filePath", "path", "absolute_path", "file"];

pub(crate) fn edited_files(payload: &Value) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut sources = vec![payload];
    for key in ["tool_input", "tool_info", "toolArgs", "parameters"] {
        if let Some(inner) = payload.get(key) {
            sources.push(inner);
        }
    }
    if let Some(inner) = payload.get("postToolUse") {
        sources.push(inner);
        if let Some(parameters) = inner.get("parameters") {
            sources.push(parameters);
        }
    }
    let parsed: Vec<Value> = sources
        .iter()
        .filter_map(|source| source.as_str())
        .filter_map(|text| serde_json::from_str(text).ok())
        .collect();
    for source in sources.iter().copied().chain(parsed.iter()) {
        for key in PATH_KEYS {
            if let Some(path) = source.get(key).and_then(Value::as_str) {
                push_unique(&mut found, PathBuf::from(path));
            }
        }
        for patch in patch_texts(source) {
            for path in patch_paths(patch) {
                push_unique(&mut found, path);
            }
        }
    }
    found
}

fn push_unique(found: &mut Vec<PathBuf>, path: PathBuf) {
    if !found.contains(&path) {
        found.push(path);
    }
}

fn patch_texts(source: &Value) -> Vec<&str> {
    let mut texts = Vec::new();
    for key in ["command", "input", "patch"] {
        match source.get(key) {
            Some(Value::String(text)) => texts.push(text.as_str()),
            Some(Value::Array(items)) => texts.extend(items.iter().filter_map(Value::as_str)),
            _ => {}
        }
    }
    texts
}

fn patch_paths(patch: &str) -> Vec<PathBuf> {
    patch
        .lines()
        .filter_map(|line| {
            ["*** Add File: ", "*** Update File: ", "*** Move to: "]
                .iter()
                .find_map(|prefix| line.trim().strip_prefix(prefix))
        })
        .map(|path| PathBuf::from(path.trim()))
        .collect()
}

fn post_tool(cwd: &Path, files: &[PathBuf]) -> Result<Option<String>> {
    let mut all = Vec::new();
    for file in files {
        let Ok(file) = cwd.join(file).canonicalize() else {
            continue;
        };
        if !file.is_file() {
            continue;
        }
        let start = file.parent().unwrap_or(cwd);
        let loaded = config::load(start, None)?;
        let root = loaded.root.canonicalize().unwrap_or(loaded.root);
        let outcome = check(
            &root,
            &loaded.config,
            vec![file],
            None,
            loaded.config.agents.autofix,
        )?;
        all.push(outcome);
    }
    let found: Vec<_> = all.iter().flat_map(errors).collect();
    if found.is_empty() {
        return Ok(None);
    }
    Ok(Some(report(&found)))
}

fn stop(cwd: &Path) -> Result<Option<String>> {
    let loaded = config::load(cwd, None)?;
    let root = loaded.root.canonicalize().unwrap_or(loaded.root);
    let Ok(changed) = changed_files(&root) else {
        return Ok(None);
    };
    if changed.is_empty() {
        return Ok(None);
    }
    let outcome = check(&root, &loaded.config, Vec::new(), Some(changed), false)?;
    let found = errors(&outcome);
    if found.is_empty() {
        return Ok(None);
    }
    Ok(Some(format!(
        "rasp found {} error(s) in changed files. Fix them before finishing (run `rasp explain <rule>` for details):\n{}",
        found.len(),
        report(&found)
    )))
}

fn session_start(cwd: &Path) -> Result<String> {
    let loaded = config::load(cwd, None)?;
    let root = loaded.root.canonicalize().unwrap_or(loaded.root);
    let summary = context::gather(&root, &loaded.config)?;
    Ok(context::render(&summary))
}

fn json_line(value: &Value) -> String {
    format!("{value}\n")
}

fn ok(stdout: String) -> Reply {
    Reply {
        stdout,
        ..Reply::default()
    }
}

pub(crate) fn respond(agent: Agent, event: Event, findings: Option<&str>) -> Reply {
    let Some(text) = findings else {
        return match agent {
            Agent::Cline => ok(json_line(&json!({ "cancel": false }))),
            _ => Reply::default(),
        };
    };
    match (agent, event) {
        (Agent::Claude, Event::PostTool) => Reply {
            stderr: text.to_owned(),
            code: 2,
            ..Reply::default()
        },
        (Agent::Claude | Agent::Codex | Agent::Copilot | Agent::Qwen, Event::Stop) => {
            ok(json_line(&json!({ "decision": "block", "reason": text })))
        }
        (Agent::Claude | Agent::Windsurf, Event::SessionStart)
        | (Agent::Windsurf, Event::PostTool | Event::Stop) => ok(text.to_owned()),
        (Agent::Codex | Agent::Qwen, Event::PostTool) => ok(json_line(&json!({
            "hookSpecificOutput": { "hookEventName": "PostToolUse", "additionalContext": text }
        }))),
        (Agent::Codex | Agent::Gemini | Agent::Qwen, Event::SessionStart) => {
            ok(json_line(&json!({
                "hookSpecificOutput": { "hookEventName": "SessionStart", "additionalContext": text }
            })))
        }
        (Agent::Cursor, Event::PostTool | Event::SessionStart) => {
            ok(json_line(&json!({ "additional_context": text })))
        }
        (Agent::Cursor, Event::Stop) => ok(json_line(&json!({ "followup_message": text }))),
        (Agent::Gemini, Event::PostTool) => ok(json_line(&json!({
            "hookSpecificOutput": { "hookEventName": "AfterTool", "additionalContext": text }
        }))),
        (Agent::Gemini, Event::Stop) => {
            ok(json_line(&json!({ "decision": "deny", "reason": text })))
        }
        (Agent::Cline, _) => ok(json_line(&json!({
            "cancel": false,
            "contextModification": text,
            "errorMessage": ""
        }))),
        (Agent::Copilot, Event::PostTool | Event::SessionStart) => {
            ok(json_line(&json!({ "additionalContext": text })))
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use serde_json::{Value, json};

    use super::{Agent, Event, edited_files, respond};

    #[test]
    fn edited_files_reads_every_agent_shape() {
        let cases = [
            json!({ "tool_input": { "file_path": "a.rs" } }),
            json!({ "file_path": "a.rs" }),
            json!({ "tool_info": { "file_path": "a.rs" } }),
            json!({ "postToolUse": { "toolName": "write_to_file", "parameters": { "path": "a.rs" } } }),
            json!({ "toolName": "edit", "toolArgs": "{\"path\":\"a.rs\"}" }),
            json!({ "tool_name": "apply_patch", "tool_input": { "command": ["apply_patch", "*** Begin Patch\n*** Update File: a.rs\n@@\n-x\n+y\n*** End Patch\n"] } }),
        ];
        for payload in cases {
            assert_eq!(
                edited_files(&payload),
                vec![PathBuf::from("a.rs")],
                "{payload}"
            );
        }
    }

    #[test]
    fn clean_results_stay_silent_except_cline() {
        for agent in [
            Agent::Claude,
            Agent::Codex,
            Agent::Cursor,
            Agent::Gemini,
            Agent::Copilot,
        ] {
            assert!(
                respond(agent, Event::Stop, None).stdout.is_empty(),
                "{agent:?}"
            );
        }
        let cline: Value =
            serde_json::from_str(&respond(Agent::Cline, Event::PostTool, None).stdout).unwrap();
        assert_eq!(cline, json!({ "cancel": false }), "cline");
    }

    #[test]
    fn findings_use_each_agent_format() {
        let reply = respond(Agent::Claude, Event::PostTool, Some("x"));
        assert_eq!((reply.code, reply.stderr.as_str()), (2, "x"), "claude");
        let parse = |agent, event| -> Value {
            serde_json::from_str(&respond(agent, event, Some("x")).stdout).unwrap()
        };
        assert_eq!(
            parse(Agent::Codex, Event::Stop)["decision"],
            "block",
            "codex"
        );
        assert_eq!(
            parse(Agent::Cursor, Event::Stop)["followup_message"],
            "x",
            "cursor"
        );
        assert_eq!(
            parse(Agent::Gemini, Event::Stop)["decision"],
            "deny",
            "gemini"
        );
        assert_eq!(
            parse(Agent::Gemini, Event::PostTool)["hookSpecificOutput"]["additionalContext"],
            "x",
            "gemini"
        );
        assert_eq!(
            parse(Agent::Cline, Event::PostTool)["contextModification"],
            "x",
            "cline"
        );
        assert_eq!(
            parse(Agent::Copilot, Event::PostTool)["additionalContext"],
            "x",
            "copilot"
        );
    }
}
