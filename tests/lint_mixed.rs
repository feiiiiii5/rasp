use std::process::Command;

#[test]
fn python_and_javascript_lint_in_one_run() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    _ = Command::new("git")
        .args(["init", "-q"])
        .current_dir(&root)
        .status()
        .unwrap();
    std::fs::write(root.join("app.py"), "import os\n").unwrap();
    std::fs::write(root.join("index.js"), "debugger;\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["lint", "."])
        .current_dir(&root)
        .env_remove("GITHUB_ACTIONS")
        .output()
        .unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(!text.contains("logger"), "{text}");
    assert!(!text.contains("panicked"), "{text}");
    assert!(text.contains("F401"), "ruff ran: {text}");
    assert!(text.contains("no-debugger"), "oxlint ran: {text}");
    assert_eq!(output.status.code(), Some(1), "{text}");
}
