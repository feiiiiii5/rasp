#![cfg(feature = "js")]

use std::io::Write as _;
use std::process::{Command, Output, Stdio};

fn format(name: &str, text: &str) -> Output {
    let dir = tempfile::tempdir().unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "--stdin-filepath", name])
        .current_dir(dir.path())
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
    child.wait_with_output().unwrap()
}

#[test]
fn flow_collections_without_a_comma_are_refused() {
    for text in [
        "a: {\n  b: c\n  d: e\n}\n",
        "a: {\"b\": 1 \"c\": 2}\n",
        "a: {\"b\": [1] c: 2}\n",
        "a: {\"b\": {} c: 2}\n",
        "a: [[1] [2]]\n",
        "a: [{} {}]\n",
        "a: [b: 1 c: 2]\n",
        "a: [b,, c]\n",
        "a: [, b]\n",
        "a: {b: 1,, c: 2}\n",
        "a: {, b: 1}\n",
    ] {
        let output = format("input.yaml", text);
        assert!(
            !output.status.success(),
            "{text}{}",
            String::from_utf8_lossy(&output.stdout)
        );
        let page = format!("# Title\n\n```yaml\n{text}```\n");
        let output = format("input.md", &page);
        assert!(output.status.success(), "{text}");
        assert_eq!(String::from_utf8(output.stdout).unwrap(), page);
    }
}

#[test]
fn flow_collections_with_commas_are_formatted() {
    for (text, expected) in [
        ("a: {b: 1,c: 2,}\n", "a: { b: 1, c: 2 }\n"),
        ("a: [b: 1,c,? d : e,]\n", "a: [b: 1, c, d: e]\n"),
        ("a: [[1],[2]]\n", "a: [[1], [2]]\n"),
        ("a: {b,c}\n", "a: { b, c }\n"),
        ("a: {b\n  : 1}\n", "a: { b: 1 }\n"),
        ("a: {}\nb: []\n", "a: {}\nb: []\n"),
    ] {
        let output = format("input.yaml", text);
        assert!(output.status.success(), "{text}");
        assert_eq!(String::from_utf8(output.stdout).unwrap(), expected);
    }
}
