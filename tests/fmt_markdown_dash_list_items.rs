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
fn an_item_of_dashes_stays_a_list_item() {
    let expected = "* one\n* --\n* two\n";
    assert_eq!(formatted("* one\n* --\n* two\n"), expected);
    assert_eq!(formatted("+ one\n+ --\n+ two\n"), expected);
}

#[test]
fn the_next_list_still_gets_the_other_marker() {
    assert_eq!(formatted("* --\n\n- one\n"), "* --\n\n- one\n");
    assert_eq!(formatted("* one\n\n+ **\n"), "* one\n\n- **\n");
    assert_eq!(formatted("* one\n  * --\n"), "- one\n  * --\n");
}
