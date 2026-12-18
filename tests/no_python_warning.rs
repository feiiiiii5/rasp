use std::path::Path;
use std::process::Command;

const NO_PYTHON: &str = "No Python files found";

fn repo(files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let root = dir.path();
    std::fs::create_dir_all(root.join(".git")).unwrap_or_else(|error| panic!("{error}"));
    for (name, text) in files {
        let path = root.join(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap_or_else(|error| panic!("{error}"));
        }
        std::fs::write(path, text).unwrap_or_else(|error| panic!("{error}"));
    }
    dir
}

fn rasp(root: &Path, args: &[&str]) -> (Option<i32>, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(args)
        .current_dir(root)
        .env("NO_COLOR", "1")
        .env("RASP_NO_CACHE", "1")
        .env_remove("GITHUB_ACTIONS")
        .output()
        .unwrap_or_else(|error| panic!("{error}"));
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    (output.status.code(), text)
}

#[test]
fn fmt_and_lint_say_nothing_about_python_in_a_repo_without_any() {
    let dir = repo(&[
        ("src/a.js", "export const a = 1;\n"),
        ("src/b.ts", "export const b: number = 2;\n"),
    ]);
    let runs: [&[&str]; 6] = [
        &["fmt", "--check"],
        &["fmt", "--check", "."],
        &["fmt", "--check", "src"],
        &["lint"],
        &["lint", "."],
        &["lint", "src"],
    ];
    for args in runs {
        let (code, text) = rasp(dir.path(), args);
        assert!(!text.contains(NO_PYTHON), "{args:?}:\n{text}");
        assert_eq!(code, Some(0), "{args:?}:\n{text}");
    }
}

#[test]
fn fmt_still_runs_ruff_and_keeps_its_warnings_when_there_is_python() {
    let dir = repo(&[
        ("a.js", "export const a = 1;\n"),
        ("app.py", "x = {  }\n"),
        ("ruff.toml", "[lint]\nselect = [\"COM812\"]\n"),
    ]);
    let (code, text) = rasp(dir.path(), &["fmt", "--check", "--no-cache", "."]);
    assert!(!text.contains(NO_PYTHON), "{text}");
    assert!(text.contains("app.py"), "{text}");
    assert!(text.contains("`COM812`"), "{text}");
    assert_eq!(code, Some(1), "{text}");
}
