use std::io::Write;
use std::path::Path;
use std::process::ExitCode;

use anyhow::{Context as _, Result, bail};
use serde_json::{Map, Value, json};

const HOOKS: &[(&str, Option<&str>, &str)] = &[
    (
        "PostToolUse",
        Some("Edit|Write|MultiEdit"),
        "rasp hook claude post-tool",
    ),
    ("Stop", None, "rasp hook claude stop"),
    ("SessionStart", None, "rasp hook claude session-start"),
];

pub(crate) fn run(root: &Path) -> Result<ExitCode> {
    let mut changes = Vec::new();
    let settings_path = root.join(".claude").join("settings.json");
    let mut settings = read_object(&settings_path)?;
    for (event, matcher, command) in HOOKS {
        if add_hook(&mut settings, event, *matcher, command)? {
            changes.push(format!(
                ".claude/settings.json: added {event} hook `{command}`"
            ));
        }
    }
    if !changes.is_empty() {
        std::fs::create_dir_all(root.join(".claude"))?;
        write_object(&settings_path, &settings)?;
    }
    let mcp_path = root.join(".mcp.json");
    let mut mcp = read_object(&mcp_path)?;
    let servers = object_entry(&mut mcp, "mcpServers", ".mcp.json")?;
    if !servers.contains_key("rasp") {
        drop(servers.insert(
            "rasp".to_owned(),
            json!({ "command": "rasp", "args": ["mcp"] }),
        ));
        write_object(&mcp_path, &mcp)?;
        changes.push(".mcp.json: added mcpServers.rasp".to_owned());
    }
    let mut out = std::io::stdout().lock();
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

fn read_object(path: &Path) -> Result<Map<String, Value>> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Map::new()),
        Err(error) => {
            return Err(error).with_context(|| format!("cannot read {}", path.display()));
        }
    };
    if text.trim().is_empty() {
        return Ok(Map::new());
    }
    match serde_json::from_str(&text)
        .with_context(|| format!("{} is not valid JSON; fix it and rerun", path.display()))?
    {
        Value::Object(map) => Ok(map),
        _ => bail!("{} must contain a JSON object", path.display()),
    }
}

fn write_object(path: &Path, value: &Map<String, Value>) -> Result<()> {
    let mut text = serde_json::to_string_pretty(value)?;
    text.push('\n');
    std::fs::write(path, text).with_context(|| format!("cannot write {}", path.display()))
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
    event: &str,
    matcher: Option<&str>,
    command: &str,
) -> Result<bool> {
    let hooks = object_entry(settings, "hooks", ".claude/settings.json")?;
    let Value::Array(groups) = hooks
        .entry(event.to_owned())
        .or_insert_with(|| Value::Array(Vec::new()))
    else {
        bail!("`hooks.{event}` in .claude/settings.json must be an array");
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

    use super::add_hook;

    #[test]
    fn hooks_merge_without_clobbering_and_are_idempotent() {
        let mut settings: Map<String, Value> = serde_json::from_value(json!({
            "model": "x",
            "hooks": { "PostToolUse": [{ "matcher": "Bash", "hooks": [{ "type": "command", "command": "other" }] }] }
        }))
        .unwrap();
        assert!(
            add_hook(
                &mut settings,
                "PostToolUse",
                Some("Edit|Write|MultiEdit"),
                "rasp hook claude post-tool"
            )
            .unwrap(),
            "first add"
        );
        assert!(
            !add_hook(
                &mut settings,
                "PostToolUse",
                Some("Edit|Write|MultiEdit"),
                "rasp hook claude post-tool"
            )
            .unwrap(),
            "second add"
        );
        assert_eq!(settings["model"], "x", "kept key");
        assert_eq!(
            settings["hooks"]["PostToolUse"].as_array().unwrap().len(),
            2,
            "kept hook"
        );
    }
}
