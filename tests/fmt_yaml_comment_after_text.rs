#![cfg(feature = "js")]

use std::io::Write as _;
use std::process::{Command, Stdio};

fn formatted(source: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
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
fn a_comment_below_a_block_text_does_not_join_it() {
    for marker in ["|", "|-", "|+", ">", ">-", "!text |"] {
        let expected = format!("run:\n  - {marker}\n    test\n  # one\n  # two\n  - build\n");
        let source = format!("run:\n  - {marker}\n      test\n    # one\n   # two\n  - build\n");
        assert_eq!(formatted(&source), expected);
        assert_eq!(formatted(&expected), expected);
    }
}

#[test]
fn a_comment_below_the_last_block_text_does_not_join_it() {
    assert_eq!(
        formatted("- |\n    test\n  # one\n"),
        "- |\n  test\n# one\n"
    );
    assert_eq!(
        formatted("a:\n  - |\n      test\n    # one\nb: 1\n"),
        "a:\n  - |\n    test\n  # one\nb: 1\n"
    );
    assert_eq!(
        formatted("- - |\n    test\n  # one\n"),
        "- - |\n    test\n  # one\n"
    );
}
