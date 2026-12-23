#![cfg(feature = "js")]

use std::io::Write as _;
use std::process::{Command, Stdio};

fn rasp(text: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".git")).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "--stdin-filepath", "input.scss"])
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
.a {
  @at-root .b &, .c & {
    d: e;
  }
  @at-root .b & {
    d: e;
  }
  @at-root (without: media) {
    d: e;
  }
}
@at-root .a, .b { c: d }
";

const EXPECTED: &str = "\
.a {
  @at-root .b &,
    .c & {
    d: e;
  }
  @at-root .b & {
    d: e;
  }
  @at-root (without: media) {
    d: e;
  }
}
@at-root .a,
  .b {
  c: d;
}
";

#[test]
fn each_selector_of_at_root_takes_its_own_line() {
    let first = rasp(SOURCE);
    assert_eq!(first, EXPECTED);
    assert_eq!(rasp(&first), first, "second run");
}

#[test]
fn the_selectors_of_extend_are_formatted() {
    let source = "\
.a {
  @extend   .b,
 .c;
  @extend .d.e,.f  !optional;
  @extend .ggggggggggggggggggggggggg, .hhhhhhhhhhhhhhhhhhhhhhhhhhhh, .iiiiiiiiiiiiiiiii !optional;
  @extend #{$j}  , %k:not(.l,.m);
  @extend .n, /* o */ .p;
}
";
    let expected = "\
.a {
  @extend .b, .c;
  @extend .d.e, .f !optional;
  @extend .ggggggggggggggggggggggggg,
    .hhhhhhhhhhhhhhhhhhhhhhhhhhhh,
    .iiiiiiiiiiiiiiiii !optional;
  @extend #{$j}, %k:not(.l, .m);
  @extend .n, /* o */ .p;
}
";
    let first = rasp(source);
    assert_eq!(first, expected);
    assert_eq!(rasp(&first), first, "second run");
}
