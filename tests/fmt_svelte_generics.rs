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
fn the_type_parameters_of_a_script_stay_as_written() {
    check(
        concat!(
            "<script lang=\"ts\" generics=\"T extends 'a' | 'b' = 'a'\">\n",
            "let a = 1\n",
            "</script>\n",
        ),
        concat!(
            "<script lang=\"ts\" generics=\"T extends 'a' | 'b' = 'a'\">\n",
            "  let a = 1;\n",
            "</script>\n",
        ),
    );
    check(
        concat!(
            "<script lang=\"ts\" generics=\"\n",
            "  T extends string,\n",
            "  U\">\n",
            "  let a = 1;\n",
            "</script>\n",
        ),
        concat!(
            "<script\n",
            "  lang=\"ts\"\n",
            "  generics=\"\n",
            "  T extends string,\n",
            "  U\"\n",
            ">\n",
            "  let a = 1;\n",
            "</script>\n",
        ),
    );
}
