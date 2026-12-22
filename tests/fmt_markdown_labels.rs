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
fn a_label_stays_as_written() {
    let source = r"[a\)b] [c\d] [e\_f][] [t][`g\h`] [k&amp;l] ![q\)r] ![s\t][]

[a\)b]: /1
[c\d]: /2
[e\_f]: /3
[`g\h`]: /4
[k&amp;l]: /5
[q\)r]: /6
[s\t]: /7
";
    assert_eq!(formatted(source), source);
    assert_eq!(
        formatted("[a   b]\n\n[a\n  b]:   /1\n"),
        "[a b]\n\n[a b]: /1\n"
    );
}
