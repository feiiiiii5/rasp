use std::path::Path;
use std::process::Command;

use serde_json::Value;

struct Run {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

impl Run {
    fn both(&self) -> String {
        format!("{}{}", self.stdout, self.stderr)
    }
}

fn rasp(dir: &Path, args: &[&str]) -> Run {
    let out = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(args)
        .current_dir(dir)
        .env("NO_COLOR", "1")
        .env("RASP_NO_CACHE", "1")
        .env_remove("GITHUB_ACTIONS")
        .env_remove("GITHUB_STEP_SUMMARY")
        .env_remove("RASP_CACHE_DIR")
        .output()
        .unwrap();
    Run {
        code: out.status.code(),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    }
}

fn mixed() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".git")).unwrap();
    std::fs::write(dir.path().join("a.py"), "import os\n").unwrap();
    std::fs::write(dir.path().join("b.ts"), "debugger;\n").unwrap();
    dir
}

fn read(dir: &Path, path: &str) -> String {
    std::fs::read_to_string(dir.join(path)).unwrap()
}

fn assert_summary_only(run: &Run) {
    assert!(
        run.stdout.contains("1 error and 1 warning in 2 files"),
        "{}",
        run.both()
    );
    assert!(!run.stdout.contains("F401"), "{}", run.both());
    assert!(!run.stdout.contains("debugger"), "{}", run.both());
}

#[test]
fn output_file_holds_one_json_report_from_every_linter() {
    let dir = mixed();
    let run = rasp(
        dir.path(),
        &["lint", "-o", "out.json", "--output-format", "json"],
    );
    assert_eq!(run.code, Some(1), "{}", run.both());
    assert_summary_only(&run);
    let report: Value = serde_json::from_str(&read(dir.path(), "out.json")).unwrap();
    let found: Vec<(&str, &str)> = report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| (d["path"].as_str().unwrap(), d["rule"].as_str().unwrap()))
        .collect();
    assert_eq!(
        found,
        [("a.py", "ruff/F401"), ("b.ts", "oxlint/eslint/no-debugger")],
        "{report}"
    );
    assert_eq!(report["summary"]["errors"], 1, "{report}");
    assert_eq!(report["summary"]["warnings"], 1, "{report}");
}

#[test]
fn output_file_writes_the_text_report_for_every_linter() {
    let dir = mixed();
    let run = rasp(dir.path(), &["lint", "--output-file", "out.txt"]);
    assert_eq!(run.code, Some(1), "{}", run.both());
    assert_summary_only(&run);
    let report = read(dir.path(), "out.txt");
    for needle in [
        "a.py\n",
        "ruff/F401",
        "b.ts\n",
        "oxlint/eslint/no-debugger",
        "1 error and 1 warning in 2 files",
    ] {
        assert!(report.contains(needle), "missing {needle}\n{report}");
    }
    assert!(!report.contains('\u{1b}'), "{report}");
}

#[test]
fn output_file_takes_the_compact_format_from_concise() {
    let dir = mixed();
    let run = rasp(
        dir.path(),
        &[
            "lint",
            "--output-file=out.txt",
            "--output-format",
            "concise",
        ],
    );
    assert_eq!(run.code, Some(1), "{}", run.both());
    let report = read(dir.path(), "out.txt");
    let lines: Vec<&str> = report.lines().collect();
    assert_eq!(lines.len(), 3, "{report}");
    assert!(
        lines[0].starts_with("a.py:1:8: error [ruff/F401] "),
        "{report}"
    );
    assert!(
        lines[1].starts_with("b.ts:1:1: warning [oxlint/eslint/no-debugger] "),
        "{report}"
    );
    assert!(
        lines[2].starts_with("1 error, 1 warning, 2 files, "),
        "{report}"
    );
}

#[test]
fn output_file_needs_a_path() {
    let dir = mixed();
    let run = rasp(dir.path(), &["lint", "-o"]);
    assert_eq!(run.code, Some(2), "{}", run.both());
    assert!(
        run.stderr
            .contains("-o needs a file, like `rasp lint -o report.json`"),
        "{}",
        run.both()
    );
}
