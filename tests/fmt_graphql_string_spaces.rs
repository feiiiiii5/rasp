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
fn spaces_at_the_ends_of_a_block_string_value_stay() {
    for source in [
        "{\n  a(b: \"\"\"  one\"\"\")\n}\n",
        "{\n  a(b: \"\"\"say \"x\" \"\"\")\n}\n",
        "{\n  a(\n    b: \"\"\"\n    one  \n      two\n    \"\"\"\n  )\n}\n",
        "input A {\n  a: String = \"\"\" one\"\"\"\n}\n",
    ] {
        assert_eq!(formatted(source), source);
        let windows = source.replace('\n', "\r\n");
        assert_eq!(formatted(&windows).replace("\r\n", "\n"), source);
    }
}

#[test]
fn a_description_loses_the_spaces_at_its_ends() {
    assert_eq!(
        formatted("\"\"\" One. \"\"\"\nscalar A\n"),
        "\"\"\"\nOne.\n\"\"\"\nscalar A\n",
    );
}
