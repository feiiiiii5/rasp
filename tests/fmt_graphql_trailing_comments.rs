#![cfg(feature = "js")]

use std::io::Write as _;
use std::path::PathBuf;
use std::process::{Command, Stdio};

const COMMENTS: [&str; 5] = [
    "",
    "  # one\n",
    "  # one\n  # two\n",
    "\n  # one\n\n  # two\n  # three\n",
    "  # one, long enough to pass the line width together with it\n  # two\n",
];

const FIELDS: [&str; 6] = [
    "type A {\n  a: Int! @col(name: \"a\", type: \"b\")\n",
    "type A {\n  a(x: Int, y: Int): Int\n",
    "query {\n  a(x: 1, y: 2)\n",
    "enum A {\n  B @c(x: 1, y: 2)\n",
    "input A {\n  a: B = { b: 1, c: 2 }\n",
    "type A {\n  a: Int! @col(name: \"a\", type: \"b\") # same line\n",
];

fn format(source: &str) -> String {
    let mut child = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "--stdin-filepath", "schema.graphql"])
        .current_dir(env!("CARGO_TARGET_TMPDIR"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(source.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{source}{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

fn prettier(source: &str) -> Option<String> {
    let program = std::env::var_os("RASP_PARITY_PRETTIER").map(PathBuf::from)?;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("schema.graphql");
    std::fs::write(&path, source).unwrap();
    let output = Command::new(program).arg(&path).output().unwrap();
    assert!(output.status.success(), "{source}");
    Some(String::from_utf8(output.stdout).unwrap())
}

#[test]
fn comments_at_the_end_of_a_block_do_not_break_the_field_above() {
    for field in FIELDS {
        for comments in COMMENTS {
            let source = format!("{field}{comments}}}\n");
            assert_eq!(format(&source), source);
            if let Some(expected) = prettier(&source) {
                assert_eq!(expected, source);
            }
        }
    }
}
