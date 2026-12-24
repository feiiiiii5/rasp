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
fn front_matter_that_no_line_closes_stays_as_written() {
    for source in [
        "---\nname: One\noptions:\n  - a\n  - b\ntags:\n  - c\n",
        "---\ntitle: One\ntext: |\n  first *line*\n\n  second\n# note\nlist:\n- a\n",
    ] {
        assert_eq!(formatted(source), source);
        let windows = source.replace('\n', "\r\n");
        assert_eq!(formatted(&windows).replace("\r\n", "\n"), source);
    }
}

#[test]
fn a_line_of_text_after_the_dashes_is_markdown() {
    assert_eq!(
        formatted("---\nname: One\n*text*\n"),
        "***\n\nname: One\n_text_\n"
    );
    assert_eq!(formatted("---\n*text*\n"), "***\n\n_text_\n");
}
