use std::path::Path;
use std::process::{Command, Output};

fn rasp(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(args)
        .current_dir(dir)
        .env("NO_COLOR", "1")
        .output()
        .unwrap()
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn fixture() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::create_dir_all(root.join("node_modules/pkg")).unwrap();
    std::fs::create_dir_all(root.join(".hidden")).unwrap();
    std::fs::write(
        root.join("src/main.rs"),
        "// entry\nfn main() {\n    let needle = 1;\n}\n\n",
    )
    .unwrap();
    std::fs::write(root.join("src/util.py"), "# helper\nneedle = 2\n").unwrap();
    std::fs::write(root.join("node_modules/pkg/index.js"), "needle\n").unwrap();
    std::fs::write(root.join(".hidden/secret.txt"), "needle\n").unwrap();
    std::fs::write(root.join("ignored.log"), "needle\n").unwrap();
    std::fs::write(root.join(".raspignore"), "*.log\n").unwrap();
    dir
}

#[test]
fn grep_reports_matches_and_respects_ignores() {
    let dir = fixture();
    let out = rasp(dir.path(), &["grep", "needle"]);
    assert!(out.status.success(), "grep exit code");
    let text = stdout(&out);
    assert!(
        text.contains("src/main.rs:3:9:     let needle = 1;"),
        "{text}"
    );
    assert!(text.contains("src/util.py:2:1: needle = 2"), "{text}");
    assert!(!text.contains("node_modules"), "default excludes: {text}");
    assert!(!text.contains("secret"), "hidden skipped: {text}");
    assert!(!text.contains("ignored.log"), "raspignore: {text}");
    let files = stdout(&rasp(
        dir.path(),
        &["grep", "-l", "-g", "*.py", "NEEDLE", "-i"],
    ));
    assert_eq!(files, "src/util.py\n", "files with matches");
    let missing = rasp(dir.path(), &["grep", "-F", "nee.le"]);
    assert_eq!(missing.status.code(), Some(1), "no match exit code");
}

#[test]
fn files_lists_by_name_and_type() {
    let dir = fixture();
    let out = stdout(&rasp(dir.path(), &["files", "--json"]));
    assert_eq!(
        out.trim(),
        r#"["src","src/main.rs","src/util.py"]"#,
        "all paths"
    );
    let dirs = stdout(&rasp(dir.path(), &["files", "--type", "d"]));
    assert_eq!(dirs, "src\n", "directories");
    let hidden = stdout(&rasp(dir.path(), &["files", "secret", "--hidden"]));
    assert_eq!(hidden, ".hidden/secret.txt\n", "hidden files");
}

#[test]
fn loc_counts_per_language() {
    let dir = fixture();
    let out = stdout(&rasp(dir.path(), &["loc", "-o", "json"]));
    let value: serde_json::Value = serde_json::from_str(&out).unwrap();
    let rust = &value["Rust"];
    assert_eq!(rust["code"], 3, "rust code: {out}");
    assert_eq!(rust["comments"], 1, "rust comments: {out}");
    assert_eq!(rust["blanks"], 1, "rust blanks: {out}");
    let files: usize = value["Total"]["children"]
        .as_object()
        .unwrap()
        .values()
        .map(|reports| reports.as_array().unwrap().len())
        .sum();
    assert_eq!(files, 3, "total files: {out}");
}

#[test]
fn grep_word_count_and_json_modes() {
    let dir = fixture();
    std::fs::write(dir.path().join("src/words.txt"), "needles\nneedle needle\n").unwrap();
    let counts = stdout(&rasp(
        dir.path(),
        &["grep", "-c", "-w", "needle", "-g", "*.txt"],
    ));
    assert_eq!(counts, "src/words.txt:1\n", "word count: {counts}");
    let loose = stdout(&rasp(dir.path(), &["grep", "-c", "needle", "-g", "*.txt"]));
    assert_eq!(loose, "src/words.txt:2\n", "substring count: {loose}");
    let json = stdout(&rasp(dir.path(), &["grep", "--json", "-F", "needle = 2"]));
    let value: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(value[0]["path"], "src/util.py", "json path: {json}");
    assert_eq!(value[0]["matches"][0]["line"], 2, "json line: {json}");
    assert_eq!(value[0]["matches"][0]["column"], 1, "json column: {json}");
}

#[test]
fn files_glob_and_file_type() {
    let dir = fixture();
    let globbed = stdout(&rasp(dir.path(), &["files", "-g", "*.py"]));
    assert_eq!(globbed, "src/util.py\n", "glob: {globbed}");
    let only_files = stdout(&rasp(dir.path(), &["files", "--type", "f", "^ma"]));
    assert_eq!(only_files, "src/main.rs\n", "type f: {only_files}");
    let none = rasp(dir.path(), &["files", "nothing-here"]);
    assert_eq!(none.status.code(), Some(1), "no match exit code");
}
