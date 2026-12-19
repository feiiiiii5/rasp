use std::path::Path;
use std::process::Command;

const MIXED: &[(&str, &str)] = &[
    ("both.md", "# T\n\n```python\nx=1\n```\n\n* item\n"),
    ("blocks_only.md", "# T\n\n```python\nx=1\n```\n"),
    ("markdown_only.md", "* item\n"),
    ("clean.md", "# ok\n"),
    ("p.py", "x=1\n"),
];

fn git(root: &Path, args: &[&str]) {
    let status = Command::new("git")
        .args(args)
        .current_dir(root)
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@example.com")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@example.com")
        .status()
        .unwrap_or_else(|error| panic!("{error}"));
    assert!(status.success(), "git {args:?}");
}

fn repo(files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    git(dir.path(), &["init", "-q"]);
    for (name, text) in files {
        let path = dir.path().join(name);
        std::fs::create_dir_all(path.parent().unwrap_or_else(|| panic!("{name}")))
            .unwrap_or_else(|error| panic!("{error}"));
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
    (
        output.status.code(),
        format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        ),
    )
}

fn read(root: &Path, name: &str) -> String {
    std::fs::read_to_string(root.join(name)).unwrap_or_else(|error| panic!("{error}"))
}

#[test]
fn check_counts_each_markdown_file_once() {
    let dir = repo(MIXED);
    let (code, out) = rasp(dir.path(), &["fmt", "--check"]);
    assert_eq!(code, Some(1), "{out}");
    assert!(out.contains("4 files need formatting"), "{out}");
    assert!(out.contains("Scanned 5 files"), "{out}");
    assert!(out.contains("would reformat blocks_only.md"), "{out}");
    assert!(out.contains("would reformat both.md  +2 -2"), "{out}");
}

#[test]
fn list_prints_each_path_once() {
    let dir = repo(MIXED);
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "-l"])
        .current_dir(dir.path())
        .env("NO_COLOR", "1")
        .env("RASP_NO_CACHE", "1")
        .output()
        .unwrap_or_else(|error| panic!("{error}"));
    let mut listed: Vec<String> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::to_owned)
        .collect();
    listed.sort();
    assert_eq!(
        listed,
        ["blocks_only.md", "both.md", "markdown_only.md", "p.py"]
    );
}

#[test]
fn write_formats_markdown_and_its_python_blocks_together() {
    let dir = repo(MIXED);
    let (code, out) = rasp(dir.path(), &["fmt"]);
    assert_eq!(code, Some(0), "{out}");
    assert!(out.contains("formatted 4 files"), "{out}");
    assert_eq!(
        read(dir.path(), "both.md"),
        "# T\n\n```python\nx = 1\n```\n\n- item\n"
    );
    let (code, out) = rasp(dir.path(), &["fmt", "--check"]);
    assert_eq!(code, Some(0), "{out}");
}

#[test]
fn an_explicit_markdown_path_gets_its_python_blocks_formatted() {
    let dir = repo(MIXED);
    let (code, out) = rasp(dir.path(), &["fmt", "blocks_only.md"]);
    assert_eq!(code, Some(0), "{out}");
    assert_eq!(
        read(dir.path(), "blocks_only.md"),
        "# T\n\n```python\nx = 1\n```\n"
    );
}

#[test]
fn staged_markdown_gets_its_python_blocks_formatted() {
    let dir = repo(&[("old.md", "# old\n")]);
    git(dir.path(), &["add", "-A"]);
    git(dir.path(), &["commit", "-qm", "init"]);
    std::fs::write(dir.path().join("new.md"), "# T\n\n```py\ny=2\n```\n")
        .unwrap_or_else(|error| panic!("{error}"));
    git(dir.path(), &["add", "new.md"]);
    let (code, out) = rasp(dir.path(), &["fmt", "--check", "--staged"]);
    assert_eq!(code, Some(1), "{out}");
    assert!(out.contains("would reformat new.md"), "{out}");
    assert!(out.contains("1 file needs formatting"), "{out}");
}

#[test]
fn python_blocks_follow_the_ruff_settings_of_the_project() {
    let dir = repo(&[
        (
            "pyproject.toml",
            "[tool.ruff]\nline-length = 20\nextend-exclude = [\"skip\"]\n\n[tool.ruff.format]\nquote-style = \"single\"\n",
        ),
        (
            "docs/guide.md",
            "# Guide\n\n```python\nx = {\"alpha\": 1, \"beta\": 22}\n```\n",
        ),
        ("skip/notes.md", "# Notes\n\n```python\nskip=1\n```\n"),
    ]);
    let (code, out) = rasp(dir.path(), &["fmt"]);
    assert_eq!(code, Some(0), "{out}");
    assert_eq!(
        read(dir.path(), "docs/guide.md"),
        "# Guide\n\n```python\nx = {\n    'alpha': 1,\n    'beta': 22,\n}\n```\n"
    );
    assert_eq!(
        read(dir.path(), "skip/notes.md"),
        "# Notes\n\n```python\nskip=1\n```\n"
    );
}
