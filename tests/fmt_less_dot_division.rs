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

fn formatted(name: &str, text: &str) -> String {
    let output = format(name, text);
    assert!(
        output.status.success(),
        "{text}{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn a_dot_division_after_a_whole_number_stays() {
    let source = "a {
  width: 2./@size;
  width: (10./@size);
  width: 2./2px;
  width: 2px./@size;
  width: 2 ./ @size;
}
";
    assert_eq!(formatted("input.less", source), source);
    assert_eq!(
        formatted("input.less", "a {\n  line-height: 2.;\n}\n"),
        "a {\n  line-height: 2;\n}\n"
    );
}

#[test]
fn a_number_with_a_dot_at_the_very_end_of_a_file_is_read() {
    assert_eq!(formatted("input.less", "@size: 0."), "@size: 0;\n");
    assert_eq!(formatted("input.less", "size: 0."), "size: 0;\n");
}
