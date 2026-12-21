use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Command, Output, Stdio};

use serde_json::{Value, json};

fn rasp(dir: &Path, args: &[&str], stdin: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(stdin.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

fn git_repo() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for args in [
        vec!["init", "-q"],
        vec!["config", "user.email", "dev@example.com"],
        vec!["config", "user.name", "dev"],
        vec!["commit", "-q", "--allow-empty", "-m", "init"],
    ] {
        let status = Command::new("git")
            .args(&args)
            .current_dir(dir.path())
            .status()
            .unwrap();
        assert!(status.success(), "git {args:?}");
    }
    dir
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

#[test]
fn post_tool_autofixes_silently() {
    let dir = git_repo();
    let file = dir.path().join("main.rs");
    std::fs::write(&file, "fn main() {}\u{200B}\n").unwrap();
    let payload = json!({ "hook_event_name": "PostToolUse", "tool_name": "Write", "cwd": dir.path(), "tool_input": { "file_path": file } });
    let output = rasp(
        dir.path(),
        &["hook", "claude", "post-tool"],
        &payload.to_string(),
    );
    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert!(output.stderr.is_empty(), "{}", text(&output.stderr));
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "fn main() {}\n",
        "fixed"
    );
}

#[test]
fn post_tool_reports_remaining_errors_with_exit_two() {
    let dir = git_repo();
    let file = dir.path().join("data.json");
    std::fs::write(&file, "{\"a\": \n").unwrap();
    let payload = json!({ "tool_name": "Edit", "cwd": dir.path(), "tool_input": { "file_path": "data.json" } });
    let output = rasp(
        dir.path(),
        &["hook", "claude", "post-tool"],
        &payload.to_string(),
    );
    assert_eq!(output.status.code(), Some(2), "exit");
    let stderr = text(&output.stderr);
    assert!(stderr.starts_with("data.json:"), "{stderr}");
    assert!(stderr.contains(" json-syntax "), "{stderr}");
    assert!(stderr.len() < 2000, "budget");
}

#[test]
fn post_tool_respects_autofix_off() {
    let dir = git_repo();
    std::fs::write(dir.path().join("rasp.toml"), "[agents]\nautofix = false\n").unwrap();
    let file = dir.path().join("main.rs");
    std::fs::write(&file, "fn main() {}\u{200B}\n").unwrap();
    let payload = json!({ "cwd": dir.path(), "tool_input": { "file_path": file } });
    let output = rasp(
        dir.path(),
        &["hook", "claude", "post-tool"],
        &payload.to_string(),
    );
    assert_eq!(output.status.code(), Some(2), "exit");
    assert!(text(&output.stderr).contains("invisible-unicode"), "rule");
}

#[test]
fn stop_blocks_on_changed_errors_and_honors_stop_hook_active() {
    let dir = git_repo();
    std::fs::write(dir.path().join("bad.json"), "{\n").unwrap();
    let payload =
        json!({ "hook_event_name": "Stop", "cwd": dir.path(), "stop_hook_active": false });
    let output = rasp(
        dir.path(),
        &["hook", "claude", "stop"],
        &payload.to_string(),
    );
    assert_eq!(output.status.code(), Some(0), "exit");
    let decision: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(decision["decision"], "block", "{decision}");
    assert!(
        decision["reason"].as_str().unwrap().contains("bad.json:"),
        "{decision}"
    );
    let payload = json!({ "cwd": dir.path(), "stop_hook_active": true });
    let output = rasp(
        dir.path(),
        &["hook", "claude", "stop"],
        &payload.to_string(),
    );
    assert_eq!(output.status.code(), Some(0), "exit");
    assert!(output.stdout.is_empty(), "no loop");
}

#[test]
fn stop_passes_when_clean() {
    let dir = git_repo();
    std::fs::write(dir.path().join("ok.json"), "{}\n").unwrap();
    let output = rasp(dir.path(), &["hook", "claude", "stop"], "{}");
    assert_eq!(output.status.code(), Some(0), "exit");
    assert!(output.stdout.is_empty(), "{}", text(&output.stdout));
}

#[test]
fn session_start_prints_context() {
    let dir = git_repo();
    std::fs::write(dir.path().join("Cargo.toml"), "[workspace]\n").unwrap();
    std::fs::create_dir_all(dir.path().join("src")).unwrap();
    std::fs::write(dir.path().join("src/lib.rs"), "\n").unwrap();
    let output = rasp(dir.path(), &["hook", "claude", "session-start"], "{}");
    assert_eq!(output.status.code(), Some(0), "exit");
    let stdout = text(&output.stdout);
    assert!(stdout.contains("languages: rust 1"), "{stdout}");
    assert!(stdout.contains("package managers: cargo"), "{stdout}");
    assert!(stdout.contains("Cargo.toml [workspace]"), "{stdout}");
    assert!(stdout.contains("top-level dirs: src"), "{stdout}");
    assert!(stdout.len() < 6000, "token budget");
}

#[test]
fn init_agents_merges_and_is_idempotent() {
    let dir = git_repo();
    std::fs::create_dir_all(dir.path().join(".claude")).unwrap();
    std::fs::write(
        dir.path().join(".claude/settings.json"),
        r#"{"model":"keep","hooks":{"Stop":[{"hooks":[{"type":"command","command":"other"}]}]}}"#,
    )
    .unwrap();
    std::fs::write(
        dir.path().join(".mcp.json"),
        r#"{"mcpServers":{"other":{"command":"x"}}}"#,
    )
    .unwrap();
    let first = rasp(dir.path(), &["init", "--agents"], "");
    assert_eq!(first.status.code(), Some(0), "{}", text(&first.stderr));
    let printed = text(&first.stdout);
    assert_eq!(printed.lines().count(), 6, "{printed}");
    assert!(
        printed
            .lines()
            .last()
            .unwrap()
            .starts_with("Wrote 5 agent settings in "),
        "{printed}"
    );
    assert!(
        dir.path().join(".claude/skills/rasp/SKILL.md").is_file(),
        "skill"
    );
    let settings: Value = serde_json::from_str(
        &std::fs::read_to_string(dir.path().join(".claude/settings.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(settings["model"], "keep", "kept");
    assert_eq!(
        settings["hooks"]["Stop"].as_array().unwrap().len(),
        2,
        "kept other stop hook"
    );
    assert_eq!(
        settings["hooks"]["PostToolUse"][0]["matcher"], "Edit|Write|MultiEdit",
        "matcher"
    );
    let mcp: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.path().join(".mcp.json")).unwrap())
            .unwrap();
    assert_eq!(mcp["mcpServers"]["other"]["command"], "x", "kept server");
    assert_eq!(
        mcp["mcpServers"]["rasp"],
        json!({"command":"rasp","args":["mcp"]}),
        "added"
    );
    let second = rasp(dir.path(), &["init", "--agents"], "");
    assert!(
        text(&second.stdout).contains("already configured"),
        "idempotent"
    );
}

#[test]
fn mcp_server_speaks_json_rpc_over_stdio() {
    let dir = git_repo();
    std::fs::write(dir.path().join("bad.json"), "{\n").unwrap();
    std::fs::write(dir.path().join("fix.rs"), "fn a() {}  \n").unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .arg("mcp")
        .current_dir(dir.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    writeln!(stdin, "{}", json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"test","version":"1"}}})).unwrap();
    writeln!(
        stdin,
        "{}",
        json!({"jsonrpc":"2.0","method":"notifications/initialized"})
    )
    .unwrap();
    let init: Value = serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap();
    assert_eq!(init["result"]["protocolVersion"], "2025-06-18", "{init}");
    assert_eq!(init["result"]["serverInfo"]["name"], "rasp", "{init}");
    let mut ask = |request: Value| -> Value {
        writeln!(stdin, "{request}").unwrap();
        serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap()
    };
    let list = ask(json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}));
    let names: Vec<&str> = list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "check",
            "fix",
            "explain",
            "rules",
            "context",
            "i18n_check",
            "i18n_missing",
            "i18n_apply"
        ],
        "{list}"
    );
    let check = ask(
        json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"check","arguments":{"paths":["bad.json"]}}}),
    );
    let structured = &check["result"]["structuredContent"];
    assert_eq!(structured["errors"], 1, "{check}");
    assert_eq!(
        structured["diagnostics"][0]["rule"], "json-syntax",
        "{check}"
    );
    assert_eq!(check["result"]["content"][0]["type"], "text", "{check}");
    let changed = ask(
        json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"check","arguments":{"changed":true}}}),
    );
    assert_eq!(
        changed["result"]["structuredContent"]["files_checked"], 2,
        "{changed}"
    );
    let preview = ask(
        json!({"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"fix","arguments":{"paths":["fix.rs"],"dry_run":true}}}),
    );
    let diff = preview["result"]["structuredContent"]["files"][0]["diff"]
        .as_str()
        .unwrap();
    assert!(diff.contains("-fn a() {}  \n+fn a() {}\n"), "{diff}");
    assert_eq!(
        std::fs::read_to_string(dir.path().join("fix.rs")).unwrap(),
        "fn a() {}  \n",
        "dry run"
    );
    let applied = ask(
        json!({"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"fix","arguments":{"paths":["fix.rs"]}}}),
    );
    assert_eq!(
        applied["result"]["structuredContent"]["dry_run"], false,
        "{applied}"
    );
    assert_eq!(
        std::fs::read_to_string(dir.path().join("fix.rs")).unwrap(),
        "fn a() {}\n",
        "applied"
    );
    let bad = ask(
        json!({"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"check","arguments":{"paths":["missing"]}}}),
    );
    assert_eq!(bad["result"]["isError"], true, "{bad}");
    assert!(
        bad["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("relative to the project root"),
        "{bad}"
    );
    let context =
        ask(json!({"jsonrpc":"2.0","id":8,"method":"tools/call","params":{"name":"context"}}));
    assert_eq!(
        context["result"]["structuredContent"]["files"], 2,
        "{context}"
    );
    let rules =
        ask(json!({"jsonrpc":"2.0","id":9,"method":"tools/call","params":{"name":"rules"}}));
    assert!(
        rules["result"]["structuredContent"]["rules"]
            .as_array()
            .unwrap()
            .len()
            > 10,
        "{rules}"
    );
    drop(ask);
    drop(stdin);
    assert!(child.wait().unwrap().success(), "clean exit");
}

fn fixture(name: &str, dir: &Path) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/agents")
        .join(format!("{name}.json"));
    let cwd = serde_json::to_string(&dir.to_string_lossy()).unwrap();
    std::fs::read_to_string(path)
        .unwrap()
        .replace("__CWD__", cwd.trim_matches('"'))
}

type Reader = fn(&Output) -> String;

fn broken_json_repo() -> tempfile::TempDir {
    let dir = git_repo();
    std::fs::write(dir.path().join("data.json"), "{\"a\": \n").unwrap();
    dir
}

#[test]
fn every_agent_post_tool_fixture_reports_in_its_format() {
    let dir = broken_json_repo();
    let expect: [(&str, Reader); 7] = [
        ("claude", |o| {
            assert_eq!(o.status.code(), Some(2), "claude exit");
            text(&o.stderr)
        }),
        ("codex", |o| {
            let v: Value = serde_json::from_slice(&o.stdout).unwrap();
            assert_eq!(v["decision"], "block", "{v}");
            v["hookSpecificOutput"]["additionalContext"]
                .as_str()
                .unwrap()
                .to_owned()
        }),
        ("cursor", |o| {
            let v: Value = serde_json::from_slice(&o.stdout).unwrap();
            v["additional_context"].as_str().unwrap().to_owned()
        }),
        ("gemini", |o| {
            let v: Value = serde_json::from_slice(&o.stdout).unwrap();
            assert_eq!(v["hookSpecificOutput"]["hookEventName"], "AfterTool", "{v}");
            v["hookSpecificOutput"]["additionalContext"]
                .as_str()
                .unwrap()
                .to_owned()
        }),
        ("windsurf", |o| text(&o.stdout)),
        ("cline", |o| {
            let v: Value = serde_json::from_slice(&o.stdout).unwrap();
            assert_eq!(v["cancel"], false, "{v}");
            v["contextModification"].as_str().unwrap().to_owned()
        }),
        ("copilot", |o| {
            let v: Value = serde_json::from_slice(&o.stdout).unwrap();
            v["additionalContext"].as_str().unwrap().to_owned()
        }),
    ];
    for (agent, read) in expect {
        let payload = fixture(&format!("{agent}-post-tool"), dir.path());
        let output = rasp(dir.path(), &["hook", agent, "post-tool"], &payload);
        if agent != "claude" {
            assert_eq!(
                output.status.code(),
                Some(0),
                "{agent}: {}",
                text(&output.stderr)
            );
        }
        let report = read(&output);
        assert!(report.starts_with("data.json:"), "{agent}: {report}");
        assert!(report.contains(" json-syntax "), "{agent}: {report}");
    }
}

#[test]
fn agent_stop_hooks_feed_findings_back_and_stop_looping() {
    let dir = broken_json_repo();
    let cwd = dir.path().to_string_lossy().into_owned();
    let cases = [
        (
            "codex",
            json!({ "cwd": cwd, "hook_event_name": "Stop", "stop_hook_active": false }),
            "decision",
            "block",
        ),
        (
            "copilot",
            json!({ "cwd": cwd, "stop_hook_active": false }),
            "decision",
            "block",
        ),
        (
            "gemini",
            json!({ "cwd": cwd, "hook_event_name": "AfterAgent" }),
            "decision",
            "deny",
        ),
        (
            "cursor",
            json!({ "workspace_roots": [cwd], "status": "completed", "loop_count": 0 }),
            "followup_message",
            "",
        ),
    ];
    for (agent, payload, key, value) in cases {
        let output = rasp(dir.path(), &["hook", agent, "stop"], &payload.to_string());
        assert_eq!(output.status.code(), Some(0), "{agent}");
        let v: Value = serde_json::from_slice(&output.stdout).unwrap();
        if value.is_empty() {
            assert!(
                v[key].as_str().unwrap().contains("data.json:"),
                "{agent}: {v}"
            );
        } else {
            assert_eq!(v[key], value, "{agent}: {v}");
        }
    }
    let looping = [
        ("codex", json!({ "cwd": cwd, "stop_hook_active": true })),
        (
            "cursor",
            json!({ "workspace_roots": [cwd], "loop_count": 1 }),
        ),
    ];
    for (agent, payload) in looping {
        let output = rasp(dir.path(), &["hook", agent, "stop"], &payload.to_string());
        assert!(output.stdout.is_empty(), "{agent} loops");
    }
    let output = rasp(
        dir.path(),
        &["hook", "cline", "stop"],
        &json!({ "workspaceRoots": [cwd], "hookName": "TaskComplete" }).to_string(),
    );
    let v: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(
        v["contextModification"]
            .as_str()
            .unwrap()
            .contains("data.json:"),
        "{v}"
    );
}

#[test]
fn agent_session_start_injects_context() {
    let dir = git_repo();
    std::fs::write(dir.path().join("Cargo.toml"), "[workspace]\n").unwrap();
    let payload = json!({ "cwd": dir.path(), "source": "startup" }).to_string();
    for (agent, pointer) in [
        ("codex", "/hookSpecificOutput/additionalContext"),
        ("gemini", "/hookSpecificOutput/additionalContext"),
        ("cursor", "/additional_context"),
        ("copilot", "/additionalContext"),
        ("cline", "/contextModification"),
    ] {
        let output = rasp(dir.path(), &["hook", agent, "session-start"], &payload);
        let v: Value = serde_json::from_slice(&output.stdout).unwrap();
        let context = v
            .pointer(pointer)
            .and_then(Value::as_str)
            .unwrap_or_default();
        assert!(context.contains("package managers: cargo"), "{agent}: {v}");
    }
}

#[test]
fn clean_edit_is_silent_for_every_agent() {
    let dir = git_repo();
    std::fs::write(dir.path().join("data.json"), "{}\n").unwrap();
    for agent in ["claude", "codex", "cursor", "gemini", "windsurf", "copilot"] {
        let payload = fixture(&format!("{agent}-post-tool"), dir.path());
        let output = rasp(dir.path(), &["hook", agent, "post-tool"], &payload);
        assert_eq!(output.status.code(), Some(0), "{agent}");
        assert!(
            output.stdout.is_empty() && output.stderr.is_empty(),
            "{agent}: {}",
            text(&output.stdout)
        );
    }
}

#[test]
fn init_agents_all_writes_every_agent_config() {
    let dir = git_repo();
    std::fs::create_dir_all(dir.path().join(".zed")).unwrap();
    std::fs::write(
        dir.path().join(".zed/settings.json"),
        "// zed settings\n{ \"theme\": \"One Dark\", }\n",
    )
    .unwrap();
    std::fs::create_dir_all(dir.path().join(".codex")).unwrap();
    std::fs::write(dir.path().join(".codex/config.toml"), "model = \"gpt-5\"\n").unwrap();
    let output = rasp(dir.path(), &["init", "--agents=all"], "");
    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    let read = |path: &str| -> Value {
        serde_json::from_str(&std::fs::read_to_string(dir.path().join(path)).unwrap()).unwrap()
    };
    let server = json!({ "command": "rasp", "args": ["mcp"] });
    assert_eq!(
        read(".codex/hooks.json")["hooks"]["PostToolUse"][0]["matcher"],
        "apply_patch|Edit|Write",
        "codex"
    );
    let codex = std::fs::read_to_string(dir.path().join(".codex/config.toml")).unwrap();
    assert!(codex.starts_with("model = \"gpt-5\"\n"), "{codex}");
    assert!(
        codex.contains("[mcp_servers.rasp]\ncommand = \"rasp\"\nargs = [\"mcp\"]"),
        "{codex}"
    );
    let cursor = read(".cursor/hooks.json");
    assert_eq!(cursor["version"], 1, "{cursor}");
    assert_eq!(
        cursor["hooks"]["afterFileEdit"][0]["command"], "rasp hook cursor post-tool",
        "{cursor}"
    );
    assert_eq!(
        read(".cursor/mcp.json")["mcpServers"]["rasp"],
        server,
        "cursor mcp"
    );
    let gemini = read(".gemini/settings.json");
    assert_eq!(
        gemini["hooks"]["AfterTool"][0]["matcher"], "write_file|replace",
        "{gemini}"
    );
    assert_eq!(
        gemini["hooks"]["AfterAgent"][0]["hooks"][0]["command"], "rasp hook gemini stop",
        "{gemini}"
    );
    assert_eq!(gemini["mcpServers"]["rasp"], server, "{gemini}");
    assert_eq!(
        read(".windsurf/hooks.json")["hooks"]["post_write_code"][0]["show_output"],
        true,
        "windsurf"
    );
    let script = dir.path().join(".clinerules/hooks/PostToolUse");
    assert_eq!(
        std::fs::read_to_string(&script).unwrap(),
        "#!/bin/sh\nexec rasp hook cline post-tool\n",
        "cline"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        assert_eq!(
            std::fs::metadata(&script).unwrap().permissions().mode() & 0o111,
            0o111,
            "executable"
        );
    }
    let zed = read(".zed/settings.json");
    assert_eq!(zed["theme"], "One Dark", "kept zed key");
    assert_eq!(zed["context_servers"]["rasp"], server, "{zed}");
    let copilot = read(".github/hooks/rasp.json");
    assert_eq!(
        copilot["hooks"]["agentStop"][0]["bash"], "rasp hook copilot stop",
        "{copilot}"
    );
    assert_eq!(
        read(".vscode/mcp.json")["servers"]["rasp"]["type"],
        "stdio",
        "vscode mcp"
    );
    let again = rasp(dir.path(), &["init", "--agents=all"], "");
    assert!(
        text(&again.stdout).contains("already configured"),
        "{}",
        text(&again.stdout)
    );
}

#[test]
fn init_agents_list_writes_only_named_agents() {
    let dir = git_repo();
    let output = rasp(dir.path(), &["init", "--agents", "cursor,gemini"], "");
    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert!(dir.path().join(".cursor/hooks.json").is_file(), "cursor");
    assert!(dir.path().join(".gemini/settings.json").is_file(), "gemini");
    assert!(!dir.path().join(".claude").exists(), "no claude");
}

#[test]
fn mcp_server_serves_resources_and_prompts_over_stdio() {
    let dir = git_repo();
    std::fs::write(
        dir.path().join("rasp.toml"),
        "[rules]\nno-em-dash = \"error\"\n",
    )
    .unwrap();
    std::fs::write(dir.path().join("bad.json"), "{\n").unwrap();
    let input = [
        json!({ "jsonrpc": "2.0", "id": 1, "method": "resources/read", "params": { "uri": "rasp://config" } }),
        json!({ "jsonrpc": "2.0", "id": 2, "method": "prompts/get", "params": { "name": "fix-findings" } }),
    ]
    .map(|m| m.to_string())
    .join("\n");
    let output = rasp(dir.path(), &["mcp"], &input);
    let replies: Vec<Value> = output
        .stdout
        .as_slice()
        .lines()
        .map(|line| serde_json::from_str(&line.unwrap()).unwrap())
        .collect();
    assert_eq!(
        replies[0]["result"]["contents"][0]["text"], "[rules]\nno-em-dash = \"error\"\n",
        "config"
    );
    let prompt = replies[1]["result"]["messages"][0]["content"]["text"]
        .as_str()
        .unwrap();
    assert!(prompt.contains("bad.json:"), "{prompt}");
}

#[test]
fn init_agents_writes_files_rasp_fmt_leaves_alone() {
    let repo = git_repo();
    std::fs::write(repo.path().join(".prettierrc"), "{ \"useTabs\": true }\n").unwrap();
    let out = rasp(
        repo.path(),
        &["init", "--agents", "claude", "cursor", "gemini"],
        "",
    );
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let mcp = std::fs::read_to_string(repo.path().join(".mcp.json")).unwrap();
    assert!(mcp.contains("\t\"mcpServers\""), "{mcp}");
    assert!(mcp.contains("\"args\": [\"mcp\"]"), "{mcp}");
    let check = rasp(
        repo.path(),
        &[
            "fmt",
            "--check",
            ".mcp.json",
            ".claude/settings.json",
            ".cursor/mcp.json",
            ".cursor/hooks.json",
            ".gemini/settings.json",
        ],
        "",
    );
    assert_eq!(
        check.status.code(),
        Some(0),
        "{}{}",
        text(&check.stdout),
        text(&check.stderr)
    );
}

#[test]
fn mcp_server_lists_capabilities_explains_rules_and_reports_bad_requests() {
    let dir = git_repo();
    let input = [
        json!({ "jsonrpc": "2.0", "id": 1, "method": "resources/list" }).to_string(),
        json!({ "jsonrpc": "2.0", "id": 2, "method": "resources/templates/list" }).to_string(),
        json!({ "jsonrpc": "2.0", "id": 3, "method": "prompts/list" }).to_string(),
        json!({ "jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": { "name": "explain", "arguments": { "rule": "no-em-dash" } } }).to_string(),
        json!({ "jsonrpc": "2.0", "id": 5, "method": "tools/call", "params": { "name": "explain", "arguments": { "rule": "nope" } } }).to_string(),
        json!({ "jsonrpc": "2.0", "id": 6, "method": "bogus/method" }).to_string(),
        "not json".to_owned(),
        json!({ "jsonrpc": "2.0", "id": 8, "method": "resources/read", "params": {} }).to_string(),
        json!({ "jsonrpc": "2.0", "id": 9, "method": "prompts/get", "params": { "name": "nope" } }).to_string(),
        json!({ "jsonrpc": "2.0", "id": 10, "method": "tools/call", "params": { "name": "nope", "arguments": {} } }).to_string(),
    ]
    .join("\n");
    let output = rasp(dir.path(), &["mcp"], &input);
    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    let replies: Vec<Value> = output
        .stdout
        .as_slice()
        .lines()
        .map(|line| serde_json::from_str(&line.unwrap()).unwrap())
        .collect();
    assert_eq!(replies.len(), 10, "{replies:#?}");
    let uris: Vec<&str> = replies[0]["result"]["resources"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["uri"].as_str().unwrap())
        .collect();
    assert!(
        uris.contains(&"rasp://rules") && uris.contains(&"rasp://config"),
        "{uris:?}"
    );
    assert_eq!(
        replies[1]["result"]["resourceTemplates"][0]["uriTemplate"],
        "rasp://rules/{id}"
    );
    let prompts: Vec<&str> = replies[2]["result"]["prompts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["name"].as_str().unwrap())
        .collect();
    assert_eq!(prompts, ["fix-findings", "explain-rule", "setup-rasp"]);
    let explained = &replies[3]["result"];
    assert_eq!(
        explained["structuredContent"]["id"], "no-em-dash",
        "{explained}"
    );
    assert_eq!(
        explained["structuredContent"]["fixable"], true,
        "{explained}"
    );
    assert_eq!(replies[4]["result"]["isError"], true);
    assert!(
        replies[4]["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("unknown rule `nope`"),
        "{}",
        replies[4]
    );
    let errors: Vec<(Value, i64)> = replies[5..]
        .iter()
        .map(|r| (r["id"].clone(), r["error"]["code"].as_i64().unwrap()))
        .collect();
    assert_eq!(
        errors,
        [
            (json!(6), -32601),
            (Value::Null, -32700),
            (json!(8), -32602),
            (json!(9), -32602),
            (json!(10), -32602),
        ],
        "{replies:#?}"
    );
    assert!(
        replies[8]["error"]["message"]
            .as_str()
            .unwrap()
            .contains("available: fix-findings, explain-rule, setup-rasp"),
        "{}",
        replies[8]
    );
}
