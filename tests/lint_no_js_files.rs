#![cfg(feature = "js")]

use std::path::Path;
use std::process::{Command, Output};

fn project(files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (name, text) in files {
        std::fs::write(dir.path().join(name), text).unwrap();
    }
    dir
}

fn lint(root: &Path, args: &[&str], json_child: bool) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_rasp"));
    _ = command
        .arg("lint")
        .args(args)
        .current_dir(root)
        .env("RASP_NO_CACHE", "1")
        .env_remove("GITHUB_ACTIONS");
    if json_child {
        _ = command.env("RASP_LINT_JSON", "1");
    }
    command.output().unwrap()
}

#[test]
fn minified_javascript_next_to_python_leaves_one_report() {
    let dir = project(&[("lib.min.js", "var a=1;\n"), ("b.py", "import os\n")]);
    let text = lint(dir.path(), &[], false);
    let shown = String::from_utf8_lossy(&text.stdout);
    assert!(shown.contains("ruff/F401"), "{shown}");
    assert!(!shown.contains("\"diagnostics\""), "{shown}");
    let json = lint(dir.path(), &["--output-format", "json"], false);
    let report: serde_json::Value = serde_json::from_slice(&json.stdout).unwrap();
    assert_eq!(report["diagnostics"].as_array().unwrap().len(), 1);
}

#[test]
fn clean_python_next_to_minified_javascript_passes() {
    let dir = project(&[("lib.min.js", "var a=1;\n"), ("b.py", "print(1)\n")]);
    let out = lint(dir.path(), &[], false);
    let shown = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(0), "{shown}");
}

#[test]
fn a_package_with_only_minified_javascript_reports_json_to_its_parent() {
    let dir = project(&[("lib.min.js", "var a=1;\n")]);
    let out = lint(dir.path(), &[], true);
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["diagnostics"], serde_json::json!([]));
    assert_eq!(out.status.code(), Some(0));
}
