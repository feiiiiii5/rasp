#![cfg(feature = "js")]

use std::io::Write as _;
use std::process::{Command, Stdio};

fn rasp(text: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".git")).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "--stdin-filepath", "input.astro"])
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

const SOURCE: &str = "\
<div>
      <style>
        /* a
         b */
        .c {
          color: red; /* d
          e */
        }
      </style>
</div>
<style lang=\"scss\">
/* f
   g */
</style>
";

const EXPECTED: &str = "\
<div>
  <style>
    /* a
     b */
    .c {
      color: red; /* d
      e */
    }
  </style>
</div>
<style lang=\"scss\">
  /* f
     g */
</style>
";

#[test]
fn the_lines_of_a_style_comment_move_with_the_style() {
    let first = rasp(SOURCE);
    assert_eq!(first, EXPECTED);
    assert_eq!(rasp(&first), first, "second run");
}

#[test]
fn a_comment_line_indented_with_other_characters_keeps_them() {
    let source = "<style>\n  /* a\n\t\t\tb\n      c */\n  d {\n    color: red;\n  }\n</style>\n";
    let expected =
        "<style>\n  /* a\n  \t\t\tb\n      c */\n  d {\n    color: red;\n  }\n</style>\n";
    assert_eq!(rasp(source), expected);
    assert_eq!(rasp(expected), expected, "second run");
}
