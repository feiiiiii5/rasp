#![cfg(feature = "js")]

use std::io::Write as _;
use std::process::{Command, Stdio};

fn rasp(text: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".git")).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "--stdin-filepath", "a.vue"])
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
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn a_function_as_event_handler_stays_one() {
    let source = r#"<template>
  <p @a="function(){}" />
  <p @b="function f(a) { b() }" />
  <p @c="function() { b() }.bind(a)" />
  <p @d="(function(){})" />
  <p v-on:e="function() { b(); c() }" />
  <p @f="(function () { a() })()" />
  <p @g="(function f() { a() } && b)" />
</template>
"#;
    let expected = r#"<template>
  <p @a="function(){}" />
  <p @b="function f(a) { b() }" />
  <p @c="function() { b() }.bind(a)" />
  <p @d="(function () {})" />
  <p v-on:e="function() { b(); c() }" />
  <p
    @f="
      (function () {
        a();
      })()
    "
  />
  <p
    @g="
      (function f() {
        a();
      }) && b
    "
  />
</template>
"#;
    assert_eq!(rasp(source), expected);
    assert_eq!(rasp(expected), expected, "second run");
}
