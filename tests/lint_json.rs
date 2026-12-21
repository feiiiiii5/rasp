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

fn has(found: &[(String, String)], rule: &str, path: &str) -> bool {
    found
        .iter()
        .any(|(found_rule, found_path)| found_rule.starts_with(rule) && found_path == path)
}

#[test]
fn either_format_flag_merges_every_engine_into_one_report() {
    for args in [
        &["--output-format", "json", "."][..],
        &["--format=json", "."],
        &["-f", "json", "."],
    ] {
        let dir = mixed();
        let output = lint(dir.path(), args);
        assert_eq!(output.status.code(), Some(1), "{args:?}");
        let report = one_document(&output);
        let found = rules(&report);
        assert!(has(&found, "ruff/F401", "app.py"), "{args:?} {found:?}");
        assert!(has(&found, "oxlint/", "web.js"), "{args:?} {found:?}");
        assert!(has(&found, "links/", "README.md"), "{args:?} {found:?}");
        let errors = report["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|d| d["severity"] == "error")
            .count();
        assert_eq!(report["summary"]["errors"], errors, "{args:?}");
        assert_eq!(report["summary"]["complete"], true, "{args:?}");
        assert_eq!(report["filesChecked"], 3, "{args:?}");
    }
}

#[test]
fn an_oxlint_only_flag_reaches_oxlint_and_ruff_still_runs() {
    let dir = mixed();
    let output = lint(
        dir.path(),
        &["--format", "json", "-A", "no-unused-vars", "."],
    );
    let found = rules(&one_document(&output));
    assert!(has(&found, "ruff/F401", "app.py"), "{found:?}");
    assert!(!has(&found, "oxlint/", "web.js"), "{found:?}");
}

#[test]
fn a_ruff_only_flag_reaches_ruff_and_oxlint_still_runs() {
    let dir = mixed();
    let output = lint(dir.path(), &["--format", "json", "--ignore", "F401", "."]);
    let found = rules(&one_document(&output));
    assert!(!has(&found, "ruff/", "app.py"), "{found:?}");
    assert!(has(&found, "oxlint/", "web.js"), "{found:?}");
}

#[test]
fn a_flag_value_one_engine_rejects_fails_instead_of_skipping_it() {
    let dir = mixed();
    let output = lint(dir.path(), &["--select", "NOPE999", "."]);
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("NOPE999"), "{stderr}");
}

#[test]
fn a_flag_for_an_engine_without_files_is_ignored() {
    let dir = project(&[("web.js", "const unused = 1;\n")]);
    let output = lint(
        dir.path(),
        &["--format", "json", "--select", "NOPE999", "."],
    );
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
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
fn python_alone_prints_rasps_json_and_ruffs_own_json_lines() {
    let dir = project(&[("app.py", "import os\n")]);
    let output = lint(dir.path(), &["--output-format", "json", "."]);
    assert_eq!(output.status.code(), Some(1));
    let report = one_document(&output);
    assert!(report.get("version").is_some(), "{report}");
    assert_eq!(
        rules(&report),
        [("ruff/F401".to_owned(), "app.py".to_owned())]
    );
    let output = lint(dir.path(), &["--output-format", "json-lines", "."]);
    assert_eq!(output.status.code(), Some(1));
    let line: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(line["code"], "F401");
}

#[test]
fn a_ruff_only_flag_beside_a_script_path_still_lints_the_script() {
    let dir = project(&[("a.js", "debugger;\n")]);
    let output = lint(dir.path(), &["--force-exclude", "a.js"]);
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(
        text.contains("no-debugger"),
        "{text}{}",
        String::from_utf8_lossy(&output.stderr)
    );
}
