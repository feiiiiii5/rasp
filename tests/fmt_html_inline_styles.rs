#![cfg(feature = "js")]

use std::io::Write as _;
use std::process::{Command, Stdio};

fn formatted(source: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "--stdin-filepath", "input.html"])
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
fn text_in_an_element_styled_to_keep_white_space_stays() {
    for style in ["pre", "pre-wrap", "pre-line", "break-spaces"] {
        let source = format!(
            "<p>one   two</p>\n<div style=\"white-space: {style}\">\n  one   <b>two   three</b>\n    four\n</div>\n"
        );
        let expected = source.replacen("one   two", "one two", 1);
        assert_eq!(formatted(&source), expected);
        assert_eq!(formatted(&expected), expected);
    }
}

#[test]
fn text_with_another_white_space_style_is_filled() {
    assert_eq!(
        formatted("<p style=\"white-space: nowrap\">one   two\n three</p>\n"),
        "<p style=\"white-space: nowrap\">one two three</p>\n"
    );
    assert_eq!(
        formatted("<p style=\"white-space: pre; white-space: normal\">one   two</p>\n"),
        "<p style=\"white-space: pre; white-space: normal\">one two</p>\n"
    );
}

#[test]
fn no_space_appears_around_an_element_styled_as_inline() {
    for display in ["inline", "inline-block", "inline-flex"] {
        let source = format!(
            "<p>a</p>\n<div style=\"display: {display}\">1</div><div style=\"display: {display}\">2</div>t\n"
        );
        assert_eq!(formatted(&source).replace("\n>", ">"), source);
    }
    assert_eq!(
        formatted("<div style=\"display: flex\">one</div><div>two</div>\n"),
        "<div style=\"display: flex\">one</div>\n<div>two</div>\n"
    );
}
