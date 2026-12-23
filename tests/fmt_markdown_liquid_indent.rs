#![cfg(feature = "js")]

use std::io::Write as _;
use std::process::{Command, Stdio};

const KEPT: &[&str] = &[
    "1. a\n{% data x %}\n\n   ![b](c)\n\n1. d\n",
    "{% data x %}\n{% data y %}\n\n   ![b](c)\n\n   - one\n   - two\n\n   ```sh\n   run\n     it\n   ```\n\n1. d\n",
    "{% if x %}\n\n  > note\n  > more\n\n{% endif %}\n\n  text\n  more\n",
    "{{ x }}\n\n   | a   | b   |\n   | --- | --- |\n   | c   | d   |\n",
];

const MOVED: &[(&str, &str)] = &[
    ("   a\n", "a\n"),
    (
        "{% data x %}\n\n## b\n\n   a\n",
        "{% data x %}\n\n## b\n\na\n",
    ),
    ("a {{ x }}\n\n   b\n", "a {{ x }}\n\nb\n"),
    ("{% x %}\n\n * a\n * b\n", "{% x %}\n\n- a\n- b\n"),
];

fn rasp(text: &str) -> String {
    let dir = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let mut child = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "--stdin-filepath", "input.md"])
        .current_dir(dir.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|error| panic!("{error}"));
    child
        .stdin
        .take()
        .unwrap_or_else(|| panic!("no stdin"))
        .write_all(text.as_bytes())
        .unwrap_or_else(|error| panic!("{error}"));
    let output = child
        .wait_with_output()
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn indented_blocks_below_a_template_tag_keep_their_indent() {
    for source in KEPT {
        assert_eq!(rasp(source), *source);
    }
}

#[test]
fn other_indented_blocks_lose_their_indent() {
    for (source, moved) in MOVED {
        assert_eq!(rasp(source), *moved);
    }
}
