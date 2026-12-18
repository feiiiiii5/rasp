use std::path::Path;
use std::process::Command;

const MIXED: &[(&str, &str)] = &[
    ("ugly.py", "x = {  }\n"),
    ("ok.py", "y = 1\n"),
    ("broken.py", "def f(:\n"),
    ("ugly.ts", "export const a = {b:1}\n"),
    ("ok.ts", "export const a = 1;\n"),
];

fn repo(files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    std::fs::create_dir_all(dir.path().join(".git")).unwrap_or_else(|error| panic!("{error}"));
    for (name, text) in files {
        std::fs::write(dir.path().join(name), text).unwrap_or_else(|error| panic!("{error}"));
    }
    dir
}

struct Run {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

fn rasp(root: &Path, args: &[&str]) -> Run {
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(args)
        .current_dir(root)
        .env("NO_COLOR", "1")
        .env("RASP_NO_CACHE", "1")
        .env_remove("GITHUB_ACTIONS")
        .output()
        .unwrap_or_else(|error| panic!("{error}"));
    Run {
        code: output.status.code(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    }
}

fn assert_no_ruff_summary(run: &Run) {
    for phrase in [
        "would be reformatted,",
        "already formatted",
        "left unchanged",
    ] {
        assert!(!run.stdout.contains(phrase), "{phrase}: {}", run.stdout);
    }
}

#[test]
fn check_counts_ruffs_files_in_the_summary() {
    let dir = repo(MIXED);
    let run = rasp(dir.path(), &["fmt", "--check"]);
    assert_eq!(run.code, Some(2), "{}{}", run.stdout, run.stderr);
    assert!(run.stdout.contains("--> ugly.py"), "{}", run.stdout);
    assert!(run.stdout.contains("--> broken.py"), "{}", run.stdout);
    assert!(
        run.stdout.contains("would reformat ugly.ts"),
        "{}",
        run.stdout
    );
    assert!(
        run.stdout
            .contains("✗ 2 files need formatting, 1 file could not be formatted"),
        "{}",
        run.stdout
    );
    assert!(run.stdout.contains("Scanned 5 files in"), "{}", run.stdout);
    assert_no_ruff_summary(&run);
}

#[test]
fn write_counts_ruffs_files_in_the_summary() {
    let dir = repo(MIXED);
    let run = rasp(dir.path(), &["fmt"]);
    assert_eq!(run.code, Some(2), "{}{}", run.stdout, run.stderr);
    assert!(run.stderr.contains("broken.py"), "{}", run.stderr);
    assert!(run.stdout.contains("formatted ugly.ts"), "{}", run.stdout);
    assert!(
        run.stdout
            .contains("✗ formatted 2 files, 1 file could not be formatted"),
        "{}",
        run.stdout
    );
    assert!(run.stdout.contains("Scanned 5 files in"), "{}", run.stdout);
    assert_no_ruff_summary(&run);
    let python = std::fs::read_to_string(dir.path().join("ugly.py"))
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(python, "x = {}\n");
}

#[test]
fn list_different_prints_only_paths() {
    let dir = repo(MIXED);
    let run = rasp(dir.path(), &["fmt", "--list-different"]);
    assert_eq!(run.code, Some(2), "{}{}", run.stdout, run.stderr);
    assert_eq!(run.stdout, "ugly.py\nugly.ts\n");
    assert!(
        run.stderr.contains("error: broken.py:1:7: invalid-syntax:"),
        "{}",
        run.stderr
    );
}

#[test]
fn list_different_prints_only_paths_in_a_python_only_repo() {
    let dir = repo(&[("a.py", "x = {  }\n"), ("b.py", "y = 2\n")]);
    let run = rasp(dir.path(), &["fmt", "-l", "--no-cache"]);
    assert_eq!(run.code, Some(1), "{}{}", run.stdout, run.stderr);
    assert_eq!(run.stdout, "a.py\n");
    assert_eq!(run.stderr, "");
}

#[test]
fn quiet_prints_errors_only() {
    for args in [
        &["fmt", "--check", "-q"][..],
        &["fmt", "-q"],
        &["fmt", "--quiet"],
    ] {
        let dir = repo(MIXED);
        let run = rasp(dir.path(), args);
        assert_eq!(run.code, Some(2), "{args:?}: {}{}", run.stdout, run.stderr);
        assert_eq!(run.stdout, "", "{args:?}");
        assert!(
            run.stderr.contains("broken.py:1:7"),
            "{args:?}: {}",
            run.stderr
        );
        assert!(!run.stderr.contains("ugly"), "{args:?}: {}", run.stderr);
    }
    let dir = repo(&[("a.py", "x = {  }\n"), ("b.py", "y = 2\n")]);
    let run = rasp(dir.path(), &["fmt", "--check", "-q", "--no-cache"]);
    assert_eq!(run.code, Some(1), "{}{}", run.stdout, run.stderr);
    assert_eq!(run.stdout, "");
    assert_eq!(run.stderr, "");
}

#[test]
fn one_file_needs_formatting() {
    let dir = repo(&[("ugly.ts", "export const a  =  1;\n")]);
    let run = rasp(dir.path(), &["fmt", "--check"]);
    assert!(
        run.stdout.contains("\u{2717} 1 file needs formatting\n"),
        "{}",
        run.stdout
    );
}

#[test]
fn a_python_only_repo_keeps_ruffs_own_output() {
    let dir = repo(&[("a.py", "x = {  }\n"), ("b.py", "y = 2\n")]);
    let check = rasp(dir.path(), &["fmt", "--check"]);
    assert_eq!(check.code, Some(1), "{}{}", check.stdout, check.stderr);
    assert!(
        check
            .stdout
            .ends_with("1 file would be reformatted, 1 file already formatted\n"),
        "{}",
        check.stdout
    );
    assert!(
        !check.stdout.contains("need formatting"),
        "{}",
        check.stdout
    );
    assert!(!check.stdout.contains("Scanned"), "{}", check.stdout);
    let write = rasp(dir.path(), &["fmt"]);
    assert_eq!(write.code, Some(0), "{}{}", write.stdout, write.stderr);
    assert_eq!(write.stdout, "1 file reformatted, 1 file left unchanged\n");
}

#[test]
fn python_too_deep_to_format_fails_the_summary() {
    let deep = format!("x = {}{}\n", "[".repeat(1100), "]".repeat(1100));
    let dir = repo(&[
        ("deep.py", &deep),
        ("ok.py", "y = 1\n"),
        ("ok.ts", "export const a = 1;\n"),
    ]);
    let run = rasp(dir.path(), &["fmt", "--check"]);
    assert_eq!(run.code, Some(2), "{}{}", run.stdout, run.stderr);
    assert!(
        run.stdout
            .contains("✗ 0 files need formatting, 1 file could not be formatted"),
        "{}",
        run.stdout
    );
    assert!(run.stdout.contains("Scanned 3 files in"), "{}", run.stdout);
}
