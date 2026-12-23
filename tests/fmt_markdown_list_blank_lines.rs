#![cfg(feature = "js")]

use std::io::Write as _;
use std::process::{Command, Stdio};

fn formatted(source: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "--stdin-filepath", "input.md"])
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
fn a_nested_list_keeps_the_blank_line_above_it() {
    for block in ["{% x %}", "$$\n  a\n  $$", "[a]: b", ":::x\n  b\n  :::"] {
        for list in ["4. c", "- c"] {
            let source = format!("- a\n\n  {block}\n\n  {list}\n");
            assert_eq!(formatted(&source), source);
        }
    }
}
