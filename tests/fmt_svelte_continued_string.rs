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
fn a_continued_string_in_a_style_is_unchanged() {
    check(
        r#"<style>
  .a::before {
    content: "one \
    two \
  three \
four";
  }
  .b::before {
    content: 'it is \
		tabbed \
      deep';
  }
</style>
"#,
        r#"<style>
  .a::before {
    content: "one \
    two \
  three \
four";
  }
  .b::before {
    content: "it is \
		tabbed \
      deep";
  }
</style>
"#,
    );
}

#[test]
fn comments_around_a_continued_string_keep_their_place() {
    check(
        r#"<style lang="scss">
  // see src/*.scss, it's here
  /* it's a comment
     over two lines */
  .a::before {
    content: "one /* two \
      three";
    color: red;
  }
  .b {
    color: blue;
  }
</style>
"#,
        r#"<style lang="scss">
  // see src/*.scss, it's here
  /* it's a comment
     over two lines */
  .a::before {
    content: "one /* two \
      three";
    color: red;
  }
  .b {
    color: blue;
  }
</style>
"#,
    );
}
