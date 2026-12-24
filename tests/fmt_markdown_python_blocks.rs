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

fn formatted_twice(text: &str) -> String {
    let dir = repo(&[("guide.md", text)]);
    let (code, out) = rasp(dir.path(), &["fmt"]);
    assert_eq!(code, Some(0), "{out}");
    let once = read(dir.path(), "guide.md");
    let (code, out) = rasp(dir.path(), &["fmt"]);
    assert_eq!(code, Some(0), "{out}");
    assert_eq!(
        read(dir.path(), "guide.md"),
        once,
        "second pass of {text:?}"
    );
    let (code, out) = rasp(dir.path(), &["fmt", "--check"]);
    assert_eq!(code, Some(0), "{out}");
    once
}

#[test]
fn a_python_fence_in_an_html_block_stays_byte_for_byte() {
    for text in [
        "# Title\n\n<div markdown=\"1\">\n```python\nfrom a import b\nx = b('y')\n```\n</div>\n\nText.\n",
        "# Title\n\n<div markdown=\"1\">\n~~~python\nfrom a import b\nx = b('y')\n~~~\n</div>\n\nText.\n",
        "- item\n\n  <div>\n  ```python\n  from a import b\n  x = b('y')\n  ```\n  </div>\n\nText.\n",
        "<pre>\n```python\nfrom a import b\n\nx = b('y')\n```\n</pre>\n\nText.\n",
        "<div>\n```python\nx=1\n</div>\n\n```js\na;\n```\n",
    ] {
        assert_eq!(formatted_twice(text), text);
    }
}

#[test]
fn an_html_block_fence_with_carriage_returns_stays_byte_for_byte() {
    let text = "<div>\r\n```python\r\nfrom a import b\r\nx = b('y')\r\n```\r\n</div>\r\n\r\n```python\r\ny = 1\r\n```\r\n";
    let dir = repo(&[
        (".prettierrc", "{\"endOfLine\":\"crlf\"}"),
        ("guide.md", text),
    ]);
    let (code, out) = rasp(dir.path(), &["fmt", "guide.md"]);
    assert_eq!(code, Some(0), "{out}");
    assert_eq!(read(dir.path(), "guide.md"), text);
}

#[test]
fn fences_outside_html_blocks_are_still_formatted_and_directives_still_apply() {
    let text = "<div>\n```python\nx=1\n```\n</div>\n\n```python\nx=1\n```\n\n<div>\n\n```python\ny=2\n```\n\n</div>\n\n<!-- fmt: off -->\n\n```python\nz=3\n```\n\n<!-- fmt: on -->\n\n~~~python\nz=3\n~~~\n";
    let expected = "<div>\n```python\nx=1\n```\n</div>\n\n```python\nx = 1\n```\n\n<div>\n\n```python\ny = 2\n```\n\n</div>\n\n<!-- fmt: off -->\n\n```python\nz=3\n```\n\n<!-- fmt: on -->\n\n```python\nz = 3\n```\n";
    assert_eq!(formatted_twice(text), expected);
}

#[test]
fn a_fragment_that_would_become_a_tuple_stays_as_written() {
    for text in [
        "# Title\n\n```python\n(\"hello\", ['ui.example.hello']),\n```\n",
        "# Title\n\n```python\ntimeout=30,\nretries=2,  # per call\n```\n",
        "# Title\n\n```python\n    timeout=30,\n    retries=2,\n```\n",
        "# Title\n\n```python\nname: str = 'x',\n```\n",
        "- item\n\n  ```python\n  'a',\n  'b',\n  ```\n",
        "# Title\n\n```python\n'#fff',\n```\n",
    ] {
        assert_eq!(formatted_twice(text), text);
    }
}

#[test]
fn whole_statements_with_commas_are_still_formatted() {
    let text = "```python\n('hello', ['ui']),\n```\n\n```python\nx = [\n  'a',\n]\ny = (1,)\n```\n\n```python\nf(a,b)\nc,d = 1,2\n```\n";
    let expected = "```python\n('hello', ['ui']),\n```\n\n```python\nx = [\n    \"a\",\n]\ny = (1,)\n```\n\n```python\nf(a, b)\nc, d = 1, 2\n```\n";
    assert_eq!(formatted_twice(text), expected);
}
