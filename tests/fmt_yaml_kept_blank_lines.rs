#![cfg(feature = "js")]

use std::io::Write as _;
use std::process::{Command, Stdio};

fn assert_unchanged(name: &str, text: &str) {
    let dir = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    std::fs::create_dir_all(dir.path().join(".git")).unwrap_or_else(|error| panic!("{error}"));
    let mut child = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "--stdin-filepath", name])
        .current_dir(dir.path())
        .env("NO_COLOR", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|error| panic!("{error}"));
    child
        .stdin
        .take()
        .unwrap_or_else(|| panic!("no stdin"))
        .write_all(text.as_bytes())
        .unwrap_or_else(|error| panic!("{error}"));
    let output = child
        .wait_with_output()
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout), text, "{name}");
}

#[test]
fn a_markdown_code_block_keeps_the_blank_lines_of_a_yaml_text() {
    for blank in ["", "\n", "\n\n\n"] {
        assert_unchanged("a.md", &format!("```yaml\na: |+\n  b\n{blank}```\n"));
        assert_unchanged(
            "a.md",
            &format!("- a\n\n  ```yaml\n  a: >+\n    b\n{blank}  ```\n"),
        );
    }
    assert_unchanged("a.md", "> ```yaml\n> a: |+\n>   b\n>\n>\n> ```\n");
    assert_unchanged("a.md", "```yaml\na: |\n  b\n```\n");
}

#[test]
fn front_matter_keeps_the_blank_lines_of_a_yaml_text() {
    for blank in ["", "\n", "\n\n\n"] {
        let front = format!("---\na: |+\n  b\n{blank}---\n\n");
        assert_unchanged("a.md", &format!("{front}Text\n"));
        assert_unchanged("a.css", &format!("{front}a {{\n  b: c;\n}}\n"));
        assert_unchanged("a.html", &format!("{front}<p>a</p>\n"));
    }
}

#[test]
fn a_vue_block_keeps_the_blank_lines_of_a_yaml_text() {
    for blank in ["", "\n", "\n\n\n"] {
        assert_unchanged(
            "a.vue",
            &format!("<i18n lang=\"yaml\">\na: |+\n  b\n{blank}</i18n>\n"),
        );
    }
}
