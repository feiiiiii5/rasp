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
fn a_pipe_in_a_link_of_a_table_cell_stays_escaped() {
    let source = r#"| a | b |
|-|-|
|[x\|y](/t/x\|y.html)|c|
|![x](/x\|y.png "q\|r")|`a\|b` d\|e|
|<http://a.b/x\|y>|<b title="x\|y">z</b>|
"#;
    let expected = r#"| a                      | b                     |
| ---------------------- | --------------------- |
| [x\|y](/t/x\|y.html)   | c                     |
| ![x](/x\|y.png "q\|r") | `a\|b` d\|e           |
| <http://a.b/x\|y>      | <b title="x\|y">z</b> |
"#;
    let first = formatted(source);
    assert_eq!(first, expected);
    assert_eq!(formatted(&first), first);
}
