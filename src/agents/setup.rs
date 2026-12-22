use std::io::Write;
use std::path::Path;
use std::process::ExitCode;

use anyhow::{Context as _, Result, bail};
use clap::ValueEnum;
use serde_json::{Map, Value, json};

pub(crate) const SKILL: &str = include_str!("../../plugin/skills/rasp/SKILL.md");

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, ValueEnum)]
pub(crate) enum Target {
    Claude,
    Codex,
    Cursor,
    Gemini,
    Windsurf,
    Cline,
    Zed,
    Copilot,
    All,
}

impl Target {
    const EVERY: [Self; 8] = [
        Self::Claude,
        Self::Codex,
        Self::Cursor,
        Self::Gemini,
        Self::Windsurf,
        Self::Cline,
        Self::Zed,
        Self::Copilot,
    ];

    const fn marker(self) -> &'static str {
        match self {
            Self::Claude | Self::All => ".claude",
            Self::Codex => ".codex",
            Self::Cursor => ".cursor",
            Self::Gemini => ".gemini",
            Self::Windsurf => ".windsurf",
            Self::Cline => ".clinerules",
            Self::Zed => ".zed",
            Self::Copilot => ".github/copilot-instructions.md",
        }
    }
}

pub(crate) fn resolve(root: &Path, requested: &[Target]) -> Vec<Target> {
    let mut targets: Vec<Target> = if requested.contains(&Target::All) {
        Target::EVERY.to_vec()
    } else if requested.is_empty() {
        Target::EVERY
            .into_iter()
            .filter(|t| *t == Target::Claude || root.join(t.marker()).exists())
            .collect()
    } else {
        requested.to_vec()
    };
    targets.sort();
    targets.dedup();
    targets
}

pub(crate) fn run(root: &Path, requested: &[Target]) -> Result<ExitCode> {
    let mut changes = Vec::new();
    for target in resolve(root, requested) {
        match target {
            Target::Claude => claude(root, &mut changes)?,
            Target::Codex => codex(root, &mut changes)?,
            Target::Cursor => cursor(root, &mut changes)?,
            Target::Gemini => gemini(root, &mut changes)?,
            Target::Windsurf => windsurf(root, &mut changes)?,
            Target::Cline => cline(root, &mut changes)?,
            Target::Zed => zed(root, &mut changes)?,
            Target::Copilot => copilot(root, &mut changes)?,
            Target::All => {}
        }
    }
    let mut out = std::io::stdout().lock();
    crate::footer::say(format!(
        "Wrote {}",
        crate::style::plural(changes.len(), "agent setting")
    ));
    if changes.is_empty() {
        writeln!(
            out,
            "rasp agent integration already configured, nothing changed"
        )?;
    } else {
        for change in changes {
            writeln!(out, "{change}")?;
        }
    }
    Ok(ExitCode::SUCCESS)
}

type Nested<'a> = &'a [(&'a str, Option<&'a str>, &'a str)];

fn nested_hooks(
    root: &Path,
    file: &str,
    hooks: Nested<'_>,
    changes: &mut Vec<String>,
) -> Result<Map<String, Value>> {
    let mut settings = read_object(&root.join(file))?;
    for (event, matcher, command) in hooks {
        if add_hook(&mut settings, file, event, *matcher, command)? {
            changes.push(format!("{file}: added {event} hook `{command}`"));
        }
    }
    Ok(settings)
}

fn mcp_server(
    settings: &mut Map<String, Value>,
    file: &str,
    key: &str,
    server: Value,
    changes: &mut Vec<String>,
) -> Result<bool> {
    let servers = object_entry(settings, key, file)?;
    if servers.contains_key("rasp") {
        return Ok(false);
    }
    drop(servers.insert("rasp".to_owned(), server));
    changes.push(format!("{file}: added {key}.rasp"));
    Ok(true)
}

fn stdio_server() -> Value {
    json!({ "command": "rasp", "args": ["mcp"] })
}

fn save(
    root: &Path,
    file: &str,
    before: usize,
    changes: &[String],
    value: &Map<String, Value>,
) -> Result<()> {
    if changes.len() > before {
        write_object(root, file, value)?;
    }
    Ok(())
}

fn claude(root: &Path, changes: &mut Vec<String>) -> Result<()> {
    let file = ".claude/settings.json";
    let before = changes.len();
    let settings = nested_hooks(
        root,
        file,
        &[
            (
                "PostToolUse",
                Some("Edit|Write|MultiEdit"),
                "rasp hook claude post-tool",
            ),
            ("Stop", None, "rasp hook claude stop"),
            ("SessionStart", None, "rasp hook claude session-start"),
        ],
        changes,
    )?;
    save(root, file, before, changes, &settings)?;
    let file = ".mcp.json";
    let before = changes.len();
    let mut mcp = read_object(&root.join(file))?;
    _ = mcp_server(&mut mcp, file, "mcpServers", stdio_server(), changes)?;
    save(root, file, before, changes, &mcp)?;
    write_new(root, ".claude/skills/rasp/SKILL.md", SKILL, false, changes)
}

fn codex(root: &Path, changes: &mut Vec<String>) -> Result<()> {
    let file = ".codex/hooks.json";
    let before = changes.len();
    let hooks = nested_hooks(
        root,
        file,
        &[
            (
                "PostToolUse",
                Some("apply_patch|Edit|Write"),
                "rasp hook codex post-tool",
            ),
            ("Stop", None, "rasp hook codex stop"),
            ("SessionStart", None, "rasp hook codex session-start"),
        ],
        changes,
    )?;
    save(root, file, before, changes, &hooks)?;
    let path = root.join(".codex/config.toml");
    let text = read_text(&path)?;
    let mut doc: toml_edit::DocumentMut = text
        .parse()
        .with_context(|| format!("{} is not valid TOML; fix it and rerun", path.display()))?;
    let servers = doc
        .entry("mcp_servers")
        .or_insert_with(|| {
            let mut table = toml_edit::Table::new();
            table.set_implicit(true);
            toml_edit::Item::Table(table)
        })
        .as_table_mut()
        .context("`mcp_servers` in .codex/config.toml must be a table")?;
    if !servers.contains_key("rasp") {
        let mut server = toml_edit::Table::new();
        drop(server.insert("command", toml_edit::value("rasp")));
        let mut args = toml_edit::Array::new();
        args.push("mcp");
        drop(server.insert("args", toml_edit::value(args)));
        drop(servers.insert("rasp", toml_edit::Item::Table(server)));
        write_file(&path, &doc.to_string())?;
        changes.push(".codex/config.toml: added mcp_servers.rasp".to_owned());
    }
    Ok(())
}

fn flat_hooks(
    settings: &mut Map<String, Value>,
    file: &str,
    hooks: &[(&str, Value)],
    key: &str,
    changes: &mut Vec<String>,
) -> Result<()> {
    let events = object_entry(settings, "hooks", file)?;
    for (event, entry) in hooks {
        let Value::Array(list) = events
            .entry((*event).to_owned())
            .or_insert_with(|| Value::Array(Vec::new()))
        else {
            bail!("`hooks.{event}` in {file} must be an array");
        };
        let command = entry.get(key).cloned().unwrap_or(Value::Null);
        if list.iter().any(|h| h.get(key) == Some(&command)) {
            continue;
        }
        list.push(entry.clone());
        changes.push(format!(
            "{file}: added {event} hook `{}`",
            command.as_str().unwrap_or_default()
        ));
    }
    Ok(())
}

fn cursor(root: &Path, changes: &mut Vec<String>) -> Result<()> {
    let file = ".cursor/hooks.json";
    let before = changes.len();
    let mut hooks = read_object(&root.join(file))?;
    if !hooks.contains_key("version") {
        drop(hooks.insert("version".to_owned(), json!(1)));
    }
    flat_hooks(
        &mut hooks,
        file,
        &[
            (
                "afterFileEdit",
                json!({ "command": "rasp hook cursor post-tool" }),
            ),
            (
                "stop",
                json!({ "command": "rasp hook cursor stop", "loop_limit": 3 }),
            ),
            (
                "sessionStart",
                json!({ "command": "rasp hook cursor session-start" }),
            ),
        ],
        "command",
        changes,
    )?;
    save(root, file, before, changes, &hooks)?;
    let file = ".cursor/mcp.json";
    let before = changes.len();
    let mut mcp = read_object(&root.join(file))?;
    _ = mcp_server(&mut mcp, file, "mcpServers", stdio_server(), changes)?;
    save(root, file, before, changes, &mcp)
}

fn gemini(root: &Path, changes: &mut Vec<String>) -> Result<()> {
    let file = ".gemini/settings.json";
    let before = changes.len();
    let mut settings = nested_hooks(
        root,
        file,
        &[
            (
                "AfterTool",
                Some("write_file|replace"),
                "rasp hook gemini post-tool",
            ),
            ("AfterAgent", None, "rasp hook gemini stop"),
            ("SessionStart", None, "rasp hook gemini session-start"),
        ],
        changes,
    )?;
    _ = mcp_server(&mut settings, file, "mcpServers", stdio_server(), changes)?;
    save(root, file, before, changes, &settings)
}

fn windsurf(root: &Path, changes: &mut Vec<String>) -> Result<()> {
    let file = ".windsurf/hooks.json";
    let before = changes.len();
    let mut hooks = read_object(&root.join(file))?;
    flat_hooks(
        &mut hooks,
        file,
        &[(
            "post_write_code",
            json!({ "command": "rasp hook windsurf post-tool", "show_output": true }),
        )],
        "command",
        changes,
    )?;
    save(root, file, before, changes, &hooks)
}

fn cline(root: &Path, changes: &mut Vec<String>) -> Result<()> {
    for (name, event) in [
        ("PostToolUse", "post-tool"),
        ("TaskComplete", "stop"),
        ("TaskStart", "session-start"),
    ] {
        let script = format!("#!/bin/sh\nexec rasp hook cline {event}\n");
        write_new(
            root,
            &format!(".clinerules/hooks/{name}"),
            &script,
            true,
            changes,
        )?;
    }
    Ok(())
}

fn zed(root: &Path, changes: &mut Vec<String>) -> Result<()> {
    let file = ".zed/settings.json";
    let before = changes.len();
    let mut settings = read_object(&root.join(file))?;
    _ = mcp_server(
        &mut settings,
        file,
        "context_servers",
        stdio_server(),
        changes,
    )?;
    save(root, file, before, changes, &settings)
}

fn copilot(root: &Path, changes: &mut Vec<String>) -> Result<()> {
    let file = ".github/hooks/rasp.json";
    let before = changes.len();
    let mut hooks = read_object(&root.join(file))?;
    if !hooks.contains_key("version") {
        drop(hooks.insert("version".to_owned(), json!(1)));
    }
    let entry = |event: &str| {
        let command = format!("rasp hook copilot {event}");
        json!({ "type": "command", "bash": command, "powershell": command, "timeoutSec": 60 })
    };
    flat_hooks(
        &mut hooks,
        file,
        &[
            ("postToolUse", entry("post-tool")),
            ("agentStop", entry("stop")),
            ("sessionStart", entry("session-start")),
        ],
        "bash",
        changes,
    )?;
    save(root, file, before, changes, &hooks)?;
    let file = ".vscode/mcp.json";
    let before = changes.len();
    let mut mcp = read_object(&root.join(file))?;
    _ = mcp_server(
        &mut mcp,
        file,
        "servers",
        json!({ "type": "stdio", "command": "rasp", "args": ["mcp"] }),
        changes,
    )?;
    save(root, file, before, changes, &mcp)
}

fn write_new(
    root: &Path,
    file: &str,
    content: &str,
    executable: bool,
    changes: &mut Vec<String>,
) -> Result<()> {
    let path = root.join(file);
    if path.exists() {
        return Ok(());
    }
    write_file(&path, content)?;
    if executable {
        make_executable(&path)?;
    }
    changes.push(format!("{file}: created"));
    Ok(())
}

#[cfg(unix)]
fn make_executable(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
        .with_context(|| format!("cannot make {} executable", path.display()))
}

#[cfg(not(unix))]
fn make_executable(_path: &Path) -> Result<()> {
    Ok(())
}

fn read_text(path: &Path) -> Result<String> {
    match crate::engine::read_text(path) {
        Ok(text) => Ok(text),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(error) => Err(error).with_context(|| format!("cannot read {}", path.display())),
    }
}

fn read_object(path: &Path) -> Result<Map<String, Value>> {
    let text = read_text(path)?;
    if text.trim().is_empty() {
        return Ok(Map::new());
    }
    let value: Value = match serde_json::from_str(&text) {
        Ok(value) => value,
        Err(_) => json5::from_str(&text)
            .with_context(|| format!("{} is not valid JSON; fix it and rerun", path.display()))?,
    };
    match value {
        Value::Object(map) => Ok(map),
        _ => bail!("{} must contain a JSON object", path.display()),
    }
}

fn write_file(path: &Path, text: &str) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("cannot create {}", parent.display()))?;
    }
    crate::write::replace(path, text).with_context(|| format!("cannot write {}", path.display()))
}

fn write_object(root: &Path, file: &str, value: &Map<String, Value>) -> Result<()> {
    let mut text = serde_json::to_string_pretty(value)?;
    text.push('\n');
    let path = root.join(file);
    let formatted = crate::config::load(root, None)
        .ok()
        .and_then(|loaded| {
            crate::fmt::Resolver::new(root, &loaded.config.fmt, crate::fmt::Discovery::Auto, &[])
                .ok()
        })
        .and_then(|resolver| {
            crate::fmt::format_file(&resolver, &path, file, &text, None)
                .ok()
                .flatten()
        });
    write_file(&path, formatted.as_deref().unwrap_or(&text))
}

fn object_entry<'map>(
    map: &'map mut Map<String, Value>,
    key: &str,
    file: &str,
) -> Result<&'map mut Map<String, Value>> {
    match map
        .entry(key.to_owned())
        .or_insert_with(|| Value::Object(Map::new()))
    {
        Value::Object(inner) => Ok(inner),
        _ => bail!("`{key}` in {file} must be an object"),
    }
}

fn add_hook(
    settings: &mut Map<String, Value>,
    file: &str,
    event: &str,
    matcher: Option<&str>,
    command: &str,
) -> Result<bool> {
    let hooks = object_entry(settings, "hooks", file)?;
    let Value::Array(groups) = hooks
        .entry(event.to_owned())
        .or_insert_with(|| Value::Array(Vec::new()))
    else {
        bail!("`hooks.{event}` in {file} must be an array");
    };
    let present = groups.iter().any(|group| {
        group
            .get("hooks")
            .and_then(Value::as_array)
            .is_some_and(|list| {
                list.iter()
                    .any(|h| h.get("command").and_then(Value::as_str) == Some(command))
            })
    });
    if present {
        return Ok(false);
    }
    let mut group = Map::new();
    if let Some(matcher) = matcher {
        drop(group.insert("matcher".to_owned(), json!(matcher)));
    }
    drop(group.insert(
        "hooks".to_owned(),
        json!([{ "type": "command", "command": command }]),
    ));
    groups.push(Value::Object(group));
    Ok(true)
}

#[cfg(test)]
mod tests {
    use serde_json::{Map, Value, json};

    use super::{Target, add_hook, resolve};

    #[test]
    fn hooks_merge_without_clobbering_and_are_idempotent() {
        let mut settings: Map<String, Value> = serde_json::from_value(json!({
            "model": "x",
            "hooks": { "PostToolUse": [{ "matcher": "Bash", "hooks": [{ "type": "command", "command": "other" }] }] }
        }))
        .unwrap();
        let file = ".claude/settings.json";
        let command = "rasp hook claude post-tool";
        assert!(
            add_hook(&mut settings, file, "PostToolUse", Some("Edit"), command).unwrap(),
            "first add"
        );
        assert!(
            !add_hook(&mut settings, file, "PostToolUse", Some("Edit"), command).unwrap(),
            "second add"
        );
        assert_eq!(settings["model"], "x", "kept key");
        assert_eq!(
            settings["hooks"]["PostToolUse"].as_array().unwrap().len(),
            2,
            "kept hook"
        );
    }

    #[test]
    fn bare_flag_detects_agents_and_all_expands() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(".cursor")).unwrap();
        assert_eq!(
            resolve(dir.path(), &[]),
            vec![Target::Claude, Target::Cursor],
            "detected"
        );
        assert_eq!(resolve(dir.path(), &[Target::All]).len(), 8, "all");
        assert_eq!(
            resolve(dir.path(), &[Target::Zed]),
            vec![Target::Zed],
            "explicit"
        );
    }
}
