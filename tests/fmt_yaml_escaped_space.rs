#![cfg(feature = "js")]

use std::io::Write as _;
use std::process::{Command, Stdio};

fn formatted(source: &str, config: Option<&str>) -> String {
    let dir = tempfile::tempdir().unwrap();
    if let Some(config) = config {
        std::fs::write(dir.path().join(".prettierrc"), config).unwrap();
    }
    let mut child = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "--stdin-filepath", "input.yaml"])
        .current_dir(dir.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(source.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn an_escaped_space_at_a_line_end_stays() {
    let source = "a: \"x\\ \n\n  y\\ \n  z\\\t\n  w\\\\  \n  v\\   \n  t\"\nb: \"x\\ \n  \"\n";
    let expected = "a: \"x\\ \n\n  y\\ \n  z\\\t\n  w\\\\\n  v\\ \n  t\"\nb: \"x\\ \n  \"\n";
    assert_eq!(formatted(source, None), expected);
    assert_eq!(formatted(expected, None), expected);
}

#[test]
fn no_line_breaks_at_an_escaped_space() {
    let word = "word ".repeat(14);
    let source = format!("a: \"{word}abcdef\\ ghijkl mnopqr\"\n");
    let expected = format!("a:\n  \"{word}\n  abcdef\\ ghijkl mnopqr\"\n").replace(" \n", "\n");
    assert_eq!(formatted(&source, Some("proseWrap: always\n")), expected);
}
