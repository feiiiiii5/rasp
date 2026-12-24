#![cfg(all(feature = "markup", feature = "js"))]

use std::io::Write as _;
use std::process::{Command, Stdio};

fn rasp(text: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".git")).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "--stdin-filepath", "a.svelte"])
        .current_dir(dir.path())
        .env("NO_COLOR", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(text.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

fn check(source: &str, expected: &str) {
    assert_eq!(rasp(source), expected);
    assert_eq!(rasp(expected), expected, "second run");
}

#[test]
fn the_attributes_of_a_tag_share_its_line_when_they_fit() {
    check(
        concat!(
            "<div\n",
            "  class=\"a\"\n",
            "  role=\"alert\"\n",
            ">\n",
            "  <Card\n",
            "    title=\"one\"\n",
            "    {open} />\n",
            "</div>\n",
        ),
        concat!(
            "<div class=\"a\" role=\"alert\">\n",
            "  <Card title=\"one\" {open} />\n",
            "</div>\n",
        ),
    );
}

#[test]
fn a_tag_that_is_too_long_has_one_attribute_per_line() {
    let expected = concat!(
        "<div\n",
        "  class=\"some-long-class another-long-class\"\n",
        "  role=\"alert\"\n",
        "  aria-label=\"A long label\"\n",
        ">\n",
        "  <p>x</p>\n",
        "</div>\n",
    );
    check(expected, expected);
}
