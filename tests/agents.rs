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
    assert_eq!(printed.lines().count(), 4, "{printed}");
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
