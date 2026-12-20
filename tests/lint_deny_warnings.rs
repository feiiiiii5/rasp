#![cfg(unix)]

use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;

fn git(root: &Path, args: &[&str]) {
    let status = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .args(args)
        .current_dir(root)
        .status()
        .unwrap();
    assert!(status.success(), "git {args:?}");
}

fn project() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    git(&root, &["init", "-q"]);
    (dir, root)
}

fn warning_hadolint(root: &Path) -> PathBuf {
    let path = root.join("hadolint-warns");
    std::fs::write(
        &path,
        "#!/bin/sh\necho '[{\"code\":\"DL3007\",\"column\":1,\"file\":\"Dockerfile\",\"level\":\"info\",\"line\":1,\"message\":\"pin the image version\"}]'\n",
    )
    .unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

fn lint(root: &Path, args: &[&str], hadolint: Option<&Path>) -> (String, Option<i32>) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_rasp"));
    _ = command
        .arg("lint")
        .args(args)
        .current_dir(root)
        .env("NO_COLOR", "1")
        .env("RASP_NO_CACHE", "1")
        .env_remove("GITHUB_ACTIONS");
    if let Some(path) = hadolint {
        _ = command.env("RASP_HADOLINT", path);
    }
    let output = command.output().unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    (text, output.status.code())
}

#[test]
fn a_warning_from_a_managed_linter_fails_only_with_deny_warnings() {
    let (_dir, root) = project();
    std::fs::write(root.join("Dockerfile"), "FROM alpine:latest\n").unwrap();
    let hadolint = warning_hadolint(&root);

    let (text, code) = lint(&root, &["Dockerfile"], Some(&hadolint));
    assert!(text.contains("hadolint/DL3007"), "{text}");
    assert!(text.contains("0 errors and 1 warning"), "{text}");
    assert_eq!(code, Some(0), "a warning alone passes\n{text}");

    let (text, code) = lint(&root, &["--deny-warnings", "Dockerfile"], Some(&hadolint));
    assert!(text.contains("hadolint/DL3007"), "{text}");
    assert_eq!(code, Some(1), "--deny-warnings fails on it\n{text}");

    let (text, code) = lint(
        &root,
        &["--deny-warnings", "--exit-zero", "Dockerfile"],
        Some(&hadolint),
    );
    assert_eq!(code, Some(0), "--exit-zero still wins\n{text}");
}

#[test]
fn deny_warnings_still_runs_ruff_beside_oxlint() {
    let (_dir, root) = project();
    std::fs::write(root.join("app.py"), "import os\n").unwrap();
    std::fs::write(root.join("index.js"), "const unused = 1;\n").unwrap();

    let (text, code) = lint(&root, &["--deny-warnings", "."], None);
    assert!(text.contains("F401"), "ruff ran: {text}");
    assert!(text.contains("no-unused-vars"), "oxlint ran: {text}");
    assert_eq!(code, Some(1), "{text}");
}

#[test]
fn deny_warnings_alone_fails_on_an_oxlint_warning_in_a_python_project() {
    let (_dir, root) = project();
    std::fs::write(root.join("app.py"), "print(1)\n").unwrap();
    std::fs::write(root.join("index.js"), "const unused = 1;\n").unwrap();

    let (text, code) = lint(&root, &["."], None);
    assert_eq!(code, Some(0), "a warning alone passes\n{text}");

    let (text, code) = lint(&root, &["--deny-warnings", "."], None);
    assert!(text.contains("no-unused-vars"), "{text}");
    assert_eq!(code, Some(1), "{text}");
}

#[test]
fn deny_warnings_keeps_ruff_for_staged_files() {
    let (_dir, root) = project();
    std::fs::write(root.join("README.md"), "# demo\n").unwrap();
    git(&root, &["add", "README.md"]);
    git(&root, &["commit", "-q", "-m", "init"]);
    std::fs::write(root.join("app.py"), "import os\n").unwrap();
    git(&root, &["add", "app.py"]);

    let (text, code) = lint(&root, &["--staged", "--deny-warnings"], None);
    assert!(text.contains("F401"), "ruff ran on the staged file: {text}");
    assert_eq!(code, Some(1), "{text}");
}
