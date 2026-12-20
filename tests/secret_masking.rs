use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Command, Output, Stdio};

use serde_json::{Value, json};

fn aws_key() -> String {
    ["AKIA", "Q7XM2PLR4TZB9WNC"].concat()
}

fn github_token() -> String {
    ["ghp_", "k3J9xQ2mR7vT4wZ8pL1nB6cY5dF0hG2sA9eU"].concat()
}

fn masked(secret: &str) -> String {
    let shown: String = secret.chars().take(4).collect();
    format!("{shown}{}", "*".repeat(secret.chars().count() - 4))
}

fn project() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let status = Command::new("git")
        .args(["init", "-q"])
        .current_dir(dir.path())
        .status()
        .unwrap();
    assert!(status.success());
    std::fs::write(
        dir.path().join("config.py"),
        format!(
            "aws_key = \"{}\"\ntoken = \"{}\"  \n",
            aws_key(),
            github_token()
        ),
    )
    .unwrap();
    dir
}

fn rasp(dir: &Path, args: &[&str], stdin: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(args)
        .current_dir(dir)
        .env("NO_COLOR", "1")
        .env("RASP_CACHE_DIR", dir.join(".cache"))
        .env_remove("GITHUB_ACTIONS")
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

fn all_output(out: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

fn assert_hidden(shown: &str) {
    assert!(!shown.contains(&aws_key()), "AWS key leaked:\n{shown}");
    assert!(
        !shown.contains(&github_token()),
        "GitHub token leaked:\n{shown}"
    );
}

#[test]
fn every_check_format_masks_secret_values() {
    let dir = project();
    for format in [
        "pretty", "compact", "json", "sarif", "github", "junit", "gitlab",
    ] {
        let out = rasp(dir.path(), &["check", "--format", format], "");
        assert_eq!(out.status.code(), Some(1), "{format}: {}", all_output(&out));
        let shown = all_output(&out);
        assert!(shown.contains("secrets"), "{format}: {shown}");
        assert_hidden(&shown);
    }
}

#[test]
fn pretty_excerpt_keeps_the_first_four_characters_and_the_caret_column() {
    let dir = project();
    let shown = all_output(&rasp(dir.path(), &["check"], ""));
    assert_hidden(&shown);
    let line = format!("aws_key = \"{}\"", masked(&aws_key()));
    let excerpt = shown
        .lines()
        .position(|l| l.ends_with(&line))
        .unwrap_or_else(|| panic!("no masked excerpt:\n{shown}"));
    let lines: Vec<&str> = shown.lines().collect();
    let prefix = lines[excerpt].len() - line.len();
    let caret = lines[excerpt + 1];
    assert_eq!(
        caret.find('^'),
        Some(prefix + "aws_key = \"".len()),
        "{shown}"
    );
}

#[test]
fn json_source_is_masked_and_positions_are_unchanged() {
    let dir = project();
    let out = rasp(dir.path(), &["check", "--format", "json"], "");
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    let diagnostics = report["diagnostics"].as_array().unwrap();
    let aws = diagnostics
        .iter()
        .find(|d| d["rule"] == "secrets" && d["line"] == 1)
        .unwrap();
    assert_eq!(
        aws["source"],
        format!("aws_key = \"{}\"", masked(&aws_key()))
    );
    assert_eq!(aws["column"], 12);
    assert_eq!(aws["end_column"], 32);
    let line_two: Vec<&Value> = diagnostics.iter().filter(|d| d["line"] == 2).collect();
    assert!(
        line_two.iter().any(|d| d["rule"] == "trailing-whitespace"),
        "{report}"
    );
    for diagnostic in line_two {
        assert_eq!(
            diagnostic["source"],
            format!("token = \"{}\"  ", masked(&github_token())),
            "{diagnostic}"
        );
    }
}

#[test]
fn secrets_stay_masked_when_the_rule_is_off() {
    let dir = project();
    std::fs::write(dir.path().join("rasp.toml"), "[rules]\nsecrets = \"off\"\n").unwrap();
    let out = rasp(dir.path(), &["check", "--format", "json"], "");
    let shown = all_output(&out);
    assert!(shown.contains("trailing-whitespace"), "{shown}");
    assert_hidden(&shown);
}

#[test]
fn result_cache_never_stores_the_secret() {
    let dir = project();
    for _ in 0..2 {
        assert_hidden(&all_output(&rasp(dir.path(), &["check"], "")));
    }
    let mut stored = 0;
    for entry in walk(&dir.path().join(".cache")) {
        let bytes = std::fs::read(&entry).unwrap();
        stored += 1;
        let text = String::from_utf8_lossy(&bytes);
        assert!(!text.contains(&aws_key()), "{}", entry.display());
        assert!(!text.contains(&github_token()), "{}", entry.display());
    }
    assert!(stored > 0, "the check cache wrote nothing");
}

fn walk(root: &Path) -> Vec<std::path::PathBuf> {
    let mut files = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                pending.push(path);
            } else {
                files.push(path);
            }
        }
    }
    files
}

#[test]
fn claude_hook_masks_secret_values() {
    let dir = project();
    let payload = json!({ "tool_name": "Write", "cwd": dir.path(), "tool_input": { "file_path": "config.py" } });
    let out = rasp(
        dir.path(),
        &["hook", "claude", "post-tool"],
        &payload.to_string(),
    );
    let shown = all_output(&out);
    assert!(shown.contains("secrets"), "{shown}");
    assert_hidden(&shown);
}

#[test]
fn mcp_check_masks_secret_values() {
    let dir = project();
    let mut child = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .arg("mcp")
        .current_dir(dir.path())
        .env("RASP_CACHE_DIR", dir.path().join(".cache"))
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
    let init = lines.next().unwrap().unwrap();
    assert!(init.contains("protocolVersion"), "{init}");
    let mut ask = |request: Value| -> String {
        writeln!(stdin, "{request}").unwrap();
        lines.next().unwrap().unwrap()
    };
    let reply = ask(
        json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"check","arguments":{}}}),
    );
    assert!(reply.contains("secrets"), "{reply}");
    assert_hidden(&reply);
    drop(stdin);
    let _status = child.wait().unwrap();
}

#[test]
fn lint_excerpts_from_external_linters_are_masked() {
    let dir = project();
    std::fs::write(
        dir.path().join("README.md"),
        format!("[setup](missing.md) uses {}\n", aws_key()),
    )
    .unwrap();
    for args in [
        vec!["lint", "README.md"],
        vec!["lint", "--output-format", "json", "README.md"],
    ] {
        let out = rasp(dir.path(), &args, "");
        let shown = all_output(&out);
        assert!(shown.contains("missing.md"), "{args:?}: {shown}");
        assert!(shown.contains(&masked(&aws_key())), "{args:?}: {shown}");
        assert_hidden(&shown);
    }
}
