#![cfg(feature = "js")]

use std::io::Write as _;
use std::process::{Command, Stdio};

fn rasp(text: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".git")).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "--stdin-filepath", "input.ts"])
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

#[test]
fn a_comment_above_an_assigned_value_stays_above_it() {
    for (source, expected) in [
        (
            "const { a, b, c: d } = // one\n  // @ts-expect-error two\n  props as any;\n",
            "const {\n  a,\n  b,\n  c: d,\n} = // one\n  // @ts-expect-error two\n  props as any;\n",
        ),
        (
            "({ a, b, c: d } = // one\n  // two\n  props);\n",
            "({\n  a,\n  b,\n  c: d,\n} = // one\n  // two\n  props);\n",
        ),
        (
            "const f: Map<Map<A, B>, Map<C, D>> = // one\n  // two\n  props;\n",
            "const f: Map<Map<A, B>, Map<C, D>> = // one\n  // two\n  props;\n",
        ),
        (
            "const { a, b, c: d } =\n  // @ts-expect-error one\n  props;\n",
            "const { a, b, c: d } =\n  // @ts-expect-error one\n  props;\n",
        ),
        (
            "const { a } = // one\n  props;\n",
            "const {\n  a,\n} = // one\n  props;\n",
        ),
        (
            "const { a, b, c: d } = // one\n  props;\n",
            "const { a, b, c: d } = props; // one\n",
        ),
    ] {
        let first = rasp(source);
        assert_eq!(first, expected, "{source}");
        assert_eq!(rasp(&first), first, "second run of {source}");
    }
}
