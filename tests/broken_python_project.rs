use std::path::Path;
use std::process::{Command, Output};

fn project() -> tempfile::TempDir {
    let project = tempfile::tempdir().unwrap();
    for (name, text) in [
        ("pyproject.toml", "[\n"),
        ("a.py", "x=1\n"),
        ("app.py", "import os\n"),
        ("config.yaml", "a:   1\n"),
        ("index.js", "debugger;\n"),
    ] {
        let path = project.path().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    project
}

fn rasp(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(args)
        .current_dir(root)
        .env_remove("GITHUB_ACTIONS")
        .output()
        .unwrap()
}

#[test]
fn fmt_formats_the_other_languages_when_ruff_cannot_read_a_config() {
    let project = project();
    let output = rasp(project.path(), &["fmt", "--check"]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(output.status.code(), Some(2), "{stdout}");
    assert!(stdout.contains("config.yaml"), "{stdout}");

    let output = rasp(project.path(), &["fmt"]);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(2), "{stderr}");
    assert_eq!(stderr.matches("pyproject.toml").count(), 1, "{stderr}");
    assert_eq!(
        std::fs::read_to_string(project.path().join("config.yaml")).unwrap(),
        "a: 1\n"
    );
}

#[test]
fn lint_keeps_the_other_findings_when_ruff_cannot_read_a_config() {
    let project = project();
    let output = rasp(project.path(), &["lint"]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(output.status.code(), Some(2), "{stdout}");
    assert!(stdout.contains("no-debugger"), "{stdout}");
    assert!(stdout.contains("ruff could not run"), "{stdout}");

    let output = rasp(project.path(), &["lint", "--output-format", "json"]);
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(output.status.code(), Some(2), "{report}");
    assert_eq!(report["summary"]["complete"], false, "{report}");
    assert_eq!(report["failed"][0]["tool"], "ruff", "{report}");
    assert_eq!(
        report["diagnostics"][0]["rule"], "oxlint/eslint/no-debugger",
        "{report}"
    );
}
