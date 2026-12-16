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
fn grep_respects_raspignore_with_ripgrep_output() {
    let dir = fixture();
    let out = rasp(
        dir.path(),
        &[
            "grep",
            "--sort",
            "path",
            "--path-separator",
            "/",
            "-n",
            "needle",
        ],
    );
    assert!(out.status.success(), "grep exit code");
    assert_eq!(
        stdout(&out),
        "node_modules/pkg/index.js:1:needle\nsrc/main.rs:3:    let needle = 1;\nsrc/util.py:2:needle = 2\n",
        "ripgrep formatted matches without raspignored or hidden files"
    );
    let missing = rasp(dir.path(), &["grep", "-F", "nee.le"]);
    assert_eq!(missing.status.code(), Some(1), "no match exit code");
    let invalid = rasp(dir.path(), &["grep", "(unclosed"]);
    assert_eq!(invalid.status.code(), Some(2), "error exit code");
}

fn slashed(output: &Output) -> String {
    stdout(output).replace('\\', "/")
}

fn sorted_lines(output: &Output) -> Vec<String> {
    let mut lines: Vec<String> = slashed(output).lines().map(str::to_owned).collect();
    lines.sort_unstable();
    lines
}

#[test]
fn files_lists_by_name_and_type() {
    let dir = fixture();
    let all = sorted_lines(&rasp(dir.path(), &["files"]));
    assert_eq!(
        all,
        [
            "node_modules/",
            "node_modules/pkg/",
            "node_modules/pkg/index.js",
            "src/",
            "src/main.rs",
            "src/util.py"
        ],
        "all paths with .raspignore applied"
    );
    let dirs = sorted_lines(&rasp(dir.path(), &["files", "--type", "d"]));
    assert_eq!(
        dirs,
        ["node_modules/", "node_modules/pkg/", "src/"],
        "directories"
    );
    let hidden = slashed(&rasp(dir.path(), &["files", "secret", "--hidden"]));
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
fn files_glob_and_file_type() {
    let dir = fixture();
    let globbed = slashed(&rasp(dir.path(), &["files", "-g", "*.py"]));
    assert_eq!(globbed, "src/util.py\n", "glob: {globbed}");
    let only_files = slashed(&rasp(dir.path(), &["files", "--type", "f", "^ma"]));
    assert_eq!(only_files, "src/main.rs\n", "type f: {only_files}");
    let none = rasp(dir.path(), &["files", "nothing-here"]);
    assert_eq!(
        none.status.code(),
        Some(0),
        "no match still succeeds, like fd"
    );
    let quiet = rasp(dir.path(), &["files", "-q", "nothing-here"]);
    assert_eq!(
        quiet.status.code(),
        Some(1),
        "quiet exits 1 without matches"
    );
}
