use std::path::Path;
use std::process::{Command, Output};

use serde_json::Value;

const TOOL_ENV: [&str; 6] = [
    "RASP_SHELLCHECK",
    "RASP_HADOLINT",
    "RASP_SHFMT",
    "RASP_OFFLINE",
    "GITHUB_ACTIONS",
    "GITHUB_STEP_SUMMARY",
];

fn project(files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let status = Command::new("git")
        .args(["init", "-q"])
        .current_dir(dir.path())
        .status()
        .unwrap();
    assert!(status.success());
    for (rel, text) in files {
        std::fs::write(dir.path().join(rel), text).unwrap();
    }
    dir
}

fn scripts() -> tempfile::TempDir {
    project(&[
        ("deploy.sh", "if [ -n \"$1\" ]; then\necho   \"hi\"\nfi\n"),
        (
            "Dockerfile",
            "FROM ubuntu:24.04\nRUN apt-get update && apt-get install -y curl\n",
        ),
    ])
}

fn rasp(root: &Path, args: &[&str], env: &[(&str, &str)]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_rasp"));
    _ = command
        .args(args)
        .current_dir(root)
        .env("NO_COLOR", "1")
        .env("RASP_TOOLS_DIR", root.join(".tools"))
        .env("RASP_CACHE_DIR", root.join(".cache"));
    for key in TOOL_ENV {
        _ = command.env_remove(key);
    }
    for (key, value) in env {
        _ = command.env(key, value);
    }
    command.output().unwrap()
}

fn offline(root: &Path, args: &[&str]) -> (String, String) {
    let output = rasp(root, args, &[("RASP_OFFLINE", "1")]);
    let stdout = String::from_utf8(output.stdout).unwrap();
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert_eq!(output.status.code(), Some(2), "{stdout}{stderr}");
    (stdout, stderr)
}

const MISSING: &str = "hadolint and shellcheck could not be installed";

#[test]
fn lint_says_it_is_incomplete_instead_of_no_problems() {
    let dir = scripts();
    for args in [
        &["lint"][..],
        &["lint", "-q"],
        &["lint", "deploy.sh", "Dockerfile"],
    ] {
        let (stdout, stderr) = offline(dir.path(), args);
        assert!(
            stdout.starts_with(&format!("✗ incomplete: {MISSING}\n")),
            "{args:?}: {stdout}"
        );
        assert!(!stdout.contains('✓'), "{args:?}: {stdout}");
        assert!(
            stderr.contains("shellcheck 0.12.0 could not be installed: shellcheck 0.12.0 is not installed and RASP_OFFLINE is set"),
            "{stderr}"
        );
    }
}

#[test]
fn lint_json_carries_the_failed_tools() {
    let dir = scripts();
    let (stdout, _) = offline(dir.path(), &["lint", "--output-format", "json"]);
    let report: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(report["summary"]["complete"], false, "{report}");
    let failed = report["failed"].as_array().unwrap();
    let mut tools: Vec<(&str, &str)> = failed
        .iter()
        .map(|f| (f["tool"].as_str().unwrap(), f["problem"].as_str().unwrap()))
        .collect();
    tools.sort_unstable();
    assert_eq!(
        tools,
        [("hadolint", "notInstalled"), ("shellcheck", "notInstalled")]
    );
    assert!(
        failed
            .iter()
            .all(|f| f["message"].as_str().unwrap().contains("RASP_OFFLINE")),
        "{report}"
    );
}

#[test]
fn every_lint_format_reports_the_failed_tools() {
    let dir = scripts();
    let (compact, _) = offline(dir.path(), &["lint", "--output-format", "concise"]);
    assert!(
        compact
            .trim_end()
            .ends_with(&format!(", incomplete: {MISSING}")),
        "{compact}"
    );
    let (github, _) = offline(dir.path(), &["lint", "--output-format", "github"]);
    for tool in ["hadolint", "shellcheck"] {
        assert!(
            github.contains(&format!(
                "::error title=rasp {tool} could not be installed::{tool} "
            )),
            "{github}"
        );
    }
    assert!(
        github.contains(&format!("✗ incomplete: {MISSING}")),
        "{github}"
    );
    let (sarif, _) = offline(dir.path(), &["lint", "--output-format", "sarif"]);
    let sarif: Value = serde_json::from_str(&sarif).unwrap();
    let invocation = &sarif["runs"][0]["invocations"][0];
    assert_eq!(invocation["executionSuccessful"], false, "{sarif}");
    assert_eq!(
        invocation["toolExecutionNotifications"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let (junit, _) = offline(dir.path(), &["lint", "--output-format", "junit"]);
    assert!(junit.contains(r#"errors="2""#), "{junit}");
    assert!(
        junit.contains(r#"<error message="hadolint could not be installed" type="rasp">"#),
        "{junit}"
    );
}

#[test]
fn a_tool_that_crashes_could_not_run() {
    let dir = project(&[(
        "Dockerfile",
        "FROM ubuntu:24.04\nRUN apt-get install -y curl\n",
    )]);
    let broken = dir.path().join(if cfg!(windows) {
        "broken.cmd"
    } else {
        "broken.sh"
    });
    if cfg!(windows) {
        std::fs::write(&broken, "@echo off\r\necho boom 1>&2\r\nexit /b 3\r\n").unwrap();
    } else {
        std::fs::write(&broken, "#!/bin/sh\necho boom >&2\nexit 3\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(&broken, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    }
    let output = rasp(
        dir.path(),
        &["lint", "--output-format", "json"],
        &[("RASP_HADOLINT", broken.to_str().unwrap())],
    );
    assert_eq!(output.status.code(), Some(0));
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["failed"][0]["tool"], "hadolint", "{report}");
    assert_eq!(report["failed"][0]["problem"], "failed", "{report}");
    let pretty = rasp(
        dir.path(),
        &["lint"],
        &[("RASP_HADOLINT", broken.to_str().unwrap())],
    );
    let stdout = String::from_utf8(pretty.stdout).unwrap();
    assert!(
        stdout.starts_with("✗ incomplete: hadolint could not run\n"),
        "{stdout}"
    );
}

#[test]
fn lint_ends_with_the_incomplete_line_after_other_engines() {
    let dir = scripts();
    std::fs::write(dir.path().join("index.js"), "export const x = 1;\n").unwrap();
    let (stdout, _) = offline(dir.path(), &["lint"]);
    let lines: Vec<&str> = stdout.trim_end().lines().collect();
    assert!(
        lines.last().is_some_and(|line| line.starts_with("Linted ")),
        "{stdout}"
    );
    assert_eq!(
        lines.iter().rev().nth(1).copied(),
        Some(format!("✗ incomplete: {MISSING}").as_str()),
        "{stdout}"
    );
}

#[test]
fn fmt_names_the_formatter_that_could_not_be_installed() {
    let dir = scripts();
    let (stdout, _) = offline(dir.path(), &["fmt", "--check", "deploy.sh"]);
    assert!(
        stdout.contains(
            "✗ 0 files need formatting, 1 file could not be formatted because shfmt could not be installed"
        ),
        "{stdout}"
    );
    let (stdout, _) = offline(dir.path(), &["fmt", "deploy.sh"]);
    assert!(
        stdout.contains(
            "✗ formatted 0 files, 1 file could not be formatted because shfmt could not be installed"
        ),
        "{stdout}"
    );
}

#[test]
fn an_unwritable_tools_dir_points_at_rasp_tools_dir_before_downloading() {
    let dir = scripts();
    let blocker = dir.path().join("not-a-dir");
    std::fs::write(&blocker, "").unwrap();
    let tools = blocker.join("tools");
    let output = rasp(
        dir.path(),
        &["lint", "Dockerfile"],
        &[
            ("RASP_TOOLS_DIR", tools.to_str().unwrap()),
            ("HTTPS_PROXY", "http://127.0.0.1:9"),
        ],
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert_eq!(output.status.code(), Some(2), "{stdout}{stderr}");
    assert!(
        stdout.starts_with("✗ incomplete: hadolint could not be installed\n"),
        "{stdout}"
    );
    assert!(
        stderr.contains("set RASP_TOOLS_DIR to a writable directory"),
        "{stderr}"
    );
    assert!(!stderr.contains("retrying download"), "{stderr}");
}

#[test]
fn ci_marks_lint_incomplete_and_reports_the_failed_tools() {
    let dir = scripts();
    let report = dir.path().join("report.json");
    let output = rasp(
        dir.path(),
        &["run", "--report", &format!("json={}", report.display())],
        &[("RASP_OFFLINE", "1")],
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert_eq!(output.status.code(), Some(1), "{stdout}");
    assert!(
        stdout.contains(&format!("✗ lint incomplete: {MISSING}, exit 2")),
        "{stdout}"
    );
    let report: Value = serde_json::from_str(&std::fs::read_to_string(report).unwrap()).unwrap();
    let lint = report["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|task| task["id"] == "lint")
        .unwrap();
    assert_eq!(lint["status"], "failed", "{lint}");
    let mut tools: Vec<&str> = lint["failed"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["tool"].as_str().unwrap())
        .collect();
    tools.sort_unstable();
    assert_eq!(tools, ["hadolint", "shellcheck"]);
}

#[cfg(unix)]
#[test]
fn ci_keeps_the_findings_of_managed_linters() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = project(&[(
        "Dockerfile",
        "FROM ubuntu:24.04\nRUN apt-get install -y curl\n",
    )]);
    let fake = dir.path().join("hadolint.sh");
    std::fs::write(
        &fake,
        "#!/bin/sh\necho '[{\"code\":\"DL3008\",\"column\":1,\"file\":\"Dockerfile\",\"level\":\"warning\",\"line\":2,\"message\":\"Pin versions in apt get install.\"}]'\nexit 1\n",
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    let report = dir.path().join("report.json");
    let output = rasp(
        dir.path(),
        &[
            "run",
            "lint",
            "--report",
            &format!("json={}", report.display()),
        ],
        &[("RASP_HADOLINT", fake.to_str().unwrap())],
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("✗ lint failed, exit 1"), "{stdout}");
    let report: Value = serde_json::from_str(&std::fs::read_to_string(report).unwrap()).unwrap();
    let lint = &report["tasks"][0];
    assert_eq!(lint["failed"], serde_json::json!([]), "{lint}");
    let rules: Vec<&str> = lint["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["rule"].as_str().unwrap())
        .collect();
    assert_eq!(rules, ["hadolint/DL3008"], "{lint}");
}

#[test]
fn a_complete_check_says_so_in_json() {
    let dir = scripts();
    let output = rasp(dir.path(), &["check", "--format", "json"], &[]);
    assert_eq!(output.status.code(), Some(0));
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["summary"]["complete"], true, "{report}");
    assert_eq!(report["failed"], serde_json::json!([]), "{report}");
}

#[cfg(unix)]
#[test]
fn lint_keeps_hadolint_findings_after_configured_text_output() {
    use std::os::unix::fs::PermissionsExt as _;

    let dir = project(&[
        ("Dockerfile", "FROM debian:12\nRUN cd /tmp && echo hi\n"),
        (".hadolint.yaml", "format: tty\n"),
    ]);
    let fake = dir.path().join("hadolint.sh");
    std::fs::write(
        &fake,
        r#"#!/bin/sh
printf '%s\n' 'Dockerfile:2 DL3003 warning: Use WORKDIR to switch to a directory'
printf '%s' '[{"code":"DL3003","column":1,"file":"Dockerfile","level":"warning","line":2,"message":"Use WORKDIR to switch to a directory"}]'
exit 1
"#,
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    let output = rasp(
        dir.path(),
        &["lint", "Dockerfile"],
        &[
            ("RASP_OFFLINE", "1"),
            ("RASP_HADOLINT", fake.to_str().unwrap()),
        ],
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert_eq!(output.status.code(), Some(1), "{stdout}{stderr}");
    assert!(stdout.contains("hadolint/DL3003"), "{stdout}");
    assert!(stderr.is_empty(), "{stderr}");
}
