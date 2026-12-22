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
fn an_indented_list_keeps_its_items() {
    for (name, rest) in [
        ("a.md", "Text\n"),
        ("a.css", "a {\n  b: c;\n}\n"),
        ("a.html", "<p>a</p>\n"),
    ] {
        assert_unchanged(name, &format!("---\n - a\n - b\n---\n\n{rest}"));
        assert_unchanged(name, &format!("---\n  a: 1\n  b: 2\n---\n\n{rest}"));
    }
}
