use std::path::Path;
use std::process::{Command, Output};

fn repo(files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    _ = Command::new("git")
        .args(["init", "-q"])
        .current_dir(dir.path())
        .status()
        .unwrap();
    for (name, body) in files {
        std::fs::write(dir.path().join(name), body).unwrap();
    }
    dir
}

fn rasp(dir: &Path, args: &[&str]) -> (String, Option<i32>) {
    let cache = dir.join(".cache-for-test");
    let output: Output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(args)
        .current_dir(dir)
        .env("NO_COLOR", "1")
        .env("RASP_CACHE_DIR", &cache)
        .env_remove("GITHUB_ACTIONS")
        .env_remove("GITHUB_STEP_SUMMARY")
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    (text, output.status.code())
}

fn passes_everywhere(files: &[(&str, &str)]) {
    let dir = repo(files);
    std::fs::write(dir.path().join(".gitignore"), ".cache-for-test/\n").unwrap();
    for args in [
        &["lint"][..],
        &["run", "lint", "--no-cache"][..],
        &["run", "--no-cache"][..],
    ] {
        let (text, code) = rasp(dir.path(), args);
        assert!(!text.contains("No files found"), "{args:?}: {text}");
        assert_eq!(code, Some(0), "{args:?}: {text}");
    }
}

#[test]
fn python_only_repo_passes_the_ci_pipeline() {
    passes_everywhere(&[("app.py", "def add(a, b):\n    return a + b\n")]);
}

#[test]
fn json_only_repo_passes_the_ci_pipeline() {
    passes_everywhere(&[("data.json", "{ \"name\": \"demo\" }\n")]);
}

#[test]
fn env_only_repo_passes_the_ci_pipeline() {
    passes_everywhere(&[(".env", "PORT=8080\n")]);
}

#[test]
fn markdown_only_repo_passes_the_ci_pipeline() {
    passes_everywhere(&[("README.md", "# Demo\n\nSome text.\n")]);
}

#[test]
fn javascript_repo_passes_the_ci_pipeline() {
    passes_everywhere(&[("app.js", "export const add = (a, b) => a + b;\n")]);
}

#[test]
fn script_findings_still_fail_the_lint_step() {
    let dir = repo(&[
        ("app.py", "def add(a, b):\n    return a + b\n"),
        ("app.js", "debugger;\n"),
        (
            ".oxlintrc.json",
            "{ \"rules\": { \"no-debugger\": \"error\" } }\n",
        ),
    ]);
    let (text, code) = rasp(dir.path(), &["run", "lint", "--no-cache"]);
    assert!(text.contains("no-debugger"), "{text}");
    assert_eq!(code, Some(1), "{text}");
}

#[test]
fn oxlint_flags_without_scripts_lint_nothing() {
    let dir = repo(&[("app.py", "def add(a, b):\n    return a + b\n")]);
    let (text, code) = rasp(dir.path(), &["lint", "--format", "json"]);
    assert!(!text.contains("No files found"), "{text}");
    assert_eq!(code, Some(0), "{text}");
}

#[test]
fn a_missing_explicit_script_still_reaches_oxlint() {
    let dir = repo(&[("app.py", "def add(a, b):\n    return a + b\n")]);
    for args in [
        &["lint", "missing.js"][..],
        &["lint", "--format", "json", "missing.js"],
    ] {
        let (text, code) = rasp(dir.path(), args);
        assert!(text.contains("No files found"), "{args:?}: {text}");
        assert_eq!(code, Some(1), "{args:?}: {text}");
    }
}

#[test]
fn a_missing_python_path_is_still_an_error() {
    let dir = repo(&[("app.py", "def add(a, b):\n    return a + b\n")]);
    let (text, code) = rasp(dir.path(), &["lint", "missing.py"]);
    assert!(text.contains("no such path missing.py"), "{text}");
    assert_eq!(code, Some(2), "{text}");
}

#[test]
fn a_short_config_flag_value_is_not_taken_for_a_path() {
    let dir = repo(&[
        ("app.js", "debugger;\n"),
        (
            "alt.json",
            "{ \"rules\": { \"no-debugger\": \"error\" } }\n",
        ),
    ]);
    let (text, code) = rasp(dir.path(), &["lint", "-c", "alt.json"]);
    assert!(text.contains("no-debugger"), "{text}");
    assert_eq!(code, Some(1), "{text}");
}
