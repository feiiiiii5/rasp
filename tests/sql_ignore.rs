#![cfg(feature = "sql")]

use std::path::Path;
use std::process::{Command, Output};

const MESSY: &str = "SELECT a   from t;\n";

fn project(files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (rel, text) in files {
        write(dir.path(), rel, text);
    }
    dir
}

fn write(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn rasp(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(args)
        .current_dir(root)
        .env("NO_COLOR", "1")
        .env("RASP_CACHE_DIR", root.join(".cache"))
        .env_remove("GITHUB_ACTIONS")
        .output()
        .unwrap()
}

fn linted(root: &Path) -> Vec<String> {
    let output = rasp(root, &["lint", "--output-format", "json", "."]);
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let mut files: Vec<String> = report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|found| found["path"].as_str().unwrap().replace('\\', "/"))
        .collect();
    files.dedup();
    files
}

fn unchanged(root: &Path, files: &[&str]) {
    for args in [&["fmt", "."][..], &["lint", "--fix", "."]] {
        drop(rasp(root, args));
        for rel in files {
            let text = std::fs::read_to_string(root.join(rel)).unwrap();
            assert!(text.starts_with(MESSY), "{args:?} changed {rel}");
        }
    }
}

#[test]
fn files_named_in_the_ignore_files_of_sqruff_are_left_alone() {
    let dir = project(&[
        (".sqruffignore", "vendor/\n"),
        ("db/.sqlfluffignore", "old/\n"),
        ("vendor/a.sql", MESSY),
        ("db/old/b.sql", MESSY),
        ("db/new.sql", MESSY),
    ]);
    assert_eq!(linted(dir.path()), ["db/new.sql"]);
    unchanged(dir.path(), &["vendor/a.sql", "db/old/b.sql"]);
    let new = std::fs::read_to_string(dir.path().join("db/new.sql")).unwrap();
    assert_eq!(new, "SELECT a FROM t;\n");
}

#[test]
fn files_over_the_size_limit_of_sqruff_are_skipped_with_a_warning() {
    let dump = format!("{MESSY}{}", "-- row\n".repeat(3000));
    let dir = project(&[
        ("dump.sql", &dump),
        ("low/.sqruff", "[sqruff]\nlarge_file_skip_byte_limit = 5\n"),
        ("low/a.sql", MESSY),
        ("off/.sqruff", "[sqruff]\nlarge_file_skip_byte_limit = 0\n"),
        ("off/dump.sql", &dump),
    ]);
    let large = "skipped dump.sql: 21019 bytes is over the large_file_skip_byte_limit of 20000";
    let low = "skipped low/a.sql: 19 bytes is over the large_file_skip_byte_limit of 5";
    for (args, skips_large) in [
        (&["fmt", "--check", "."][..], false),
        (&["lint", "."], true),
    ] {
        for _ in 0..2 {
            let output = rasp(dir.path(), args);
            let stderr = String::from_utf8_lossy(&output.stderr).replace('\\', "/");
            assert!(stderr.contains(low), "{args:?}: {stderr}");
            assert_eq!(stderr.contains(large), skips_large, "{args:?}: {stderr}");
        }
    }
    assert_eq!(linted(dir.path()), ["off/dump.sql"]);
    unchanged(dir.path(), &["low/a.sql"]);
    for name in ["dump.sql", "off/dump.sql"] {
        let formatted = std::fs::read_to_string(dir.path().join(name)).unwrap();
        assert_eq!(formatted, dump.replace(MESSY, "SELECT a FROM t;\n"));
    }
}

#[test]
fn a_file_over_the_limit_of_characters_is_skipped() {
    let limits = "[sqruff]\nlarge_file_skip_char_limit = 5\n";
    let dir = project(&[(".sqruff", limits), ("a.sql", MESSY)]);
    let output = rasp(dir.path(), &["fmt", "."]);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let warning = "skipped a.sql: 19 characters is over the large_file_skip_char_limit of 5";
    assert!(stderr.contains(warning), "{stderr}");
    unchanged(dir.path(), &["a.sql"]);
}

#[test]
fn an_ignore_file_that_cannot_be_read_stops_the_run() {
    let dir = project(&[
        (".sqruffignore", "vendor/\n[z-a]\n"),
        ("vendor/a.sql", MESSY),
        ("b.sql", MESSY),
    ]);
    for args in [&["fmt", "."][..], &["lint", "--fix", "."]] {
        let output = rasp(dir.path(), args);
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains(".sqruffignore"), "{stderr}");
    }
    unchanged(dir.path(), &["vendor/a.sql", "b.sql"]);
}

#[test]
fn a_file_that_prettierignore_names_is_not_reported_for_its_size() {
    let dump = format!("{MESSY}{}", "-- row\n".repeat(3000));
    let dir = project(&[(".prettierignore", "dump.sql\n"), ("dump.sql", &dump)]);
    let output = rasp(dir.path(), &["fmt", "."]);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!stderr.contains("dump.sql"), "{stderr}");
}
