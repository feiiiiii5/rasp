#![cfg(feature = "js")]

use std::io::Write as _;
use std::process::{Command, Stdio};

fn formatted(source: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "--stdin-filepath", "input.graphql"])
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
fn a_comment_in_a_list_type_stays_out_of_the_default_value() {
    let source = "input A {\n  a: [ # one\n    ID!\n  ]! = \"\"\"x\"\"\"\n}\n";
    let expected = "input A {\n  a: [ID!]! = # one\n  \"\"\"\n  x\n  \"\"\"\n}\n";
    assert_eq!(formatted(source), expected);
    assert_eq!(formatted(expected), expected);
}

#[test]
fn comments_in_a_list_type_keep_their_own_lines() {
    let source = "type A {\n  a: [\n    # one\n    ID # two\n  ]\n}\n";
    let expected = "type A {\n  a: [ID]\n  # one\n  # two\n}\n";
    assert_eq!(formatted(source), expected);
    assert_eq!(formatted(expected), expected);
}

#[test]
fn a_comment_after_a_list_type_does_not_join_the_next_one() {
    let source = "input A {\n  a: [ID # one\n  ] =\n  # two\n  1\n}\n";
    let expected = "input A {\n  a: [ID] = # one\n  # two\n  1\n}\n";
    assert_eq!(formatted(source), expected);
    assert_eq!(formatted(expected), expected);
}
