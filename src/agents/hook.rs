use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context as _, Result};
use clap::ValueEnum;
use serde::Deserialize;

use super::{changed_files, check, context, errors, report};
use crate::config;

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(crate) enum Agent {
    Claude,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(crate) enum Event {
    PostTool,
    Stop,
    SessionStart,
}

#[derive(Debug, Default, Deserialize)]
struct ToolInput {
    file_path: Option<PathBuf>,
}

#[derive(Debug, Default, Deserialize)]
struct Payload {
    cwd: Option<PathBuf>,
    #[serde(default)]
    tool_input: ToolInput,
    #[serde(default)]
    stop_hook_active: bool,
}

pub(crate) fn run(_agent: Agent, event: Event) -> Result<ExitCode> {
    let mut input = String::new();
    _ = std::io::stdin()
        .read_to_string(&mut input)
        .context("cannot read hook payload from stdin")?;
    let payload: Payload = if input.trim().is_empty() {
        Payload::default()
    } else {
        serde_json::from_str(&input).context(
            "hook payload on stdin is not valid JSON; Claude Code pipes it automatically",
        )?
    };
    let cwd = match &payload.cwd {
        Some(dir) => dir.clone(),
        None => std::env::current_dir()?,
    };
    match event {
        Event::PostTool => post_tool(&cwd, &payload),
        Event::Stop => stop(&cwd, &payload),
        Event::SessionStart => session_start(&cwd),
    }
}

fn post_tool(cwd: &Path, payload: &Payload) -> Result<ExitCode> {
    let Some(file) = &payload.tool_input.file_path else {
        return Ok(ExitCode::SUCCESS);
    };
    let Ok(file) = cwd.join(file).canonicalize() else {
        return Ok(ExitCode::SUCCESS);
    };
    if !file.is_file() {
        return Ok(ExitCode::SUCCESS);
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
    let found = errors(&outcome);
    if found.is_empty() {
        return Ok(ExitCode::SUCCESS);
    }
    let mut err = std::io::stderr().lock();
    write!(err, "{}", report(&found))?;
    Ok(ExitCode::from(2))
}

fn stop(cwd: &Path, payload: &Payload) -> Result<ExitCode> {
    if payload.stop_hook_active {
        return Ok(ExitCode::SUCCESS);
    }
    let loaded = config::load(cwd, None)?;
    let root = loaded.root.canonicalize().unwrap_or(loaded.root);
    let Ok(changed) = changed_files(&root) else {
        return Ok(ExitCode::SUCCESS);
    };
    if changed.is_empty() {
        return Ok(ExitCode::SUCCESS);
    }
    let outcome = check(&root, &loaded.config, Vec::new(), Some(changed), false)?;
    let found = errors(&outcome);
    if found.is_empty() {
        return Ok(ExitCode::SUCCESS);
    }
    let reason = format!(
        "rasp found {} error(s) in changed files. Fix them before finishing (run `rasp explain <rule>` for details):\n{}",
        found.len(),
        report(&found)
    );
    let mut out = std::io::stdout().lock();
    serde_json::to_writer(
        &mut out,
        &serde_json::json!({ "decision": "block", "reason": reason }),
    )?;
    writeln!(out)?;
    Ok(ExitCode::SUCCESS)
}

fn session_start(cwd: &Path) -> Result<ExitCode> {
    let loaded = config::load(cwd, None)?;
    let root = loaded.root.canonicalize().unwrap_or(loaded.root);
    let summary = context::gather(&root, &loaded.config)?;
    let mut out = std::io::stdout().lock();
    write!(out, "{}", context::render(&summary))?;
    Ok(ExitCode::SUCCESS)
}
