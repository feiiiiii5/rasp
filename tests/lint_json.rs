use std::path::Path;
use std::process::{Command, Output};

use serde_json::Value;

const CLEARED_ENV: [&str; 6] = [
    "RASP_LYCHEE",
    "RASP_LINT_JSON",
    "GITHUB_ACTIONS",
    "CLAUDECODE",
    "AI_AGENT",
    "CLAUDE_CODE_ENTRYPOINT",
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

fn mixed() -> tempfile::TempDir {
    project(&[
        ("README.md", "# Demo\n\nSee [the guide](missing.md).\n"),
        ("app.py", "import os\n"),
        ("web.js", "const unused = 1;\n"),
    ])
}

fn lint(root: &Path, args: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_rasp"));
    _ = command
        .arg("lint")
        .args(args)
        .current_dir(root)
        .env("NO_COLOR", "1")
        .env("RASP_TOOLS_DIR", root.join(".tools"))
        .env("RASP_CACHE_DIR", root.join(".cache"));
    for key in CLEARED_ENV {
        _ = command.env_remove(key);
    }
    command.output().unwrap()
}

fn one_document(output: &Output) -> Value {
    let stdout = String::from_utf8_lossy(&output.stdout);
    serde_json::from_str(&stdout).unwrap_or_else(|error| {
        panic!(
            "stdout is not one JSON document ({error}):\n{stdout}\n{}",
            String::from_utf8_lossy(&output.stderr)
        )
    })
}

fn rules(report: &Value) -> Vec<(String, String)> {
    report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| {
            (
                d["rule"].as_str().unwrap().to_owned(),
                d["path"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

#[test]
fn output_format_json_merges_ruff_and_official_tools_into_one_report() {
    let dir = mixed();
    let output = lint(dir.path(), &["--output-format", "json", "."]);
    assert_eq!(output.status.code(), Some(1));
    let report = one_document(&output);
    let found = rules(&report);
    assert!(
        found.contains(&("ruff/F401".to_owned(), "app.py".to_owned())),
        "{found:?}"
    );
    assert!(
        found
            .iter()
            .any(|(rule, path)| rule.starts_with("links/") && path == "README.md"),
        "{found:?}"
    );
    assert!(found.iter().all(|(_, path)| path != "web.js"), "{found:?}");
    let errors = report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["severity"] == "error")
        .count();
    assert_eq!(report["summary"]["errors"], errors);
    assert_eq!(report["summary"]["complete"], true);
    assert_eq!(report["filesChecked"], 2);
}

#[test]
fn format_json_merges_oxlint_and_official_tools_into_one_report() {
    let dir = mixed();
    let output = lint(dir.path(), &["--format=json", "."]);
    let report = one_document(&output);
    let found = rules(&report);
    assert!(found.iter().any(|(_, path)| path == "web.js"), "{found:?}");
    assert!(
        found
            .iter()
            .any(|(rule, path)| rule.starts_with("links/") && path == "README.md"),
        "{found:?}"
    );
    assert!(
        found.iter().all(|(rule, _)| !rule.starts_with("ruff/")),
        "{found:?}"
    );
}

#[test]
fn sarif_from_several_linters_is_one_document() {
    let dir = mixed();
    let output = lint(dir.path(), &["--output-format", "sarif", "."]);
    assert_eq!(output.status.code(), Some(1));
    let sarif = one_document(&output);
    let results = sarif["runs"][0]["results"].as_array().unwrap();
    assert!(results.len() >= 2, "{sarif}");
}

#[test]
fn python_alone_keeps_ruff_json() {
    let dir = project(&[("app.py", "import os\n")]);
    let output = lint(dir.path(), &["--output-format", "json", "."]);
    assert_eq!(output.status.code(), Some(1));
    let items = one_document(&output);
    let items = items.as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["code"], "F401");
}
