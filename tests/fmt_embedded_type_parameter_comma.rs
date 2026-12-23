#![cfg(all(feature = "js", feature = "markup"))]

use std::io::Write as _;
use std::process::{Command, Stdio};

fn rasp(name: &str, text: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".git")).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "--stdin-filepath", name])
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

fn check(name: &str, source: &str, expected: &str) {
    assert_eq!(rasp(name, source), expected);
    assert_eq!(rasp(name, expected), expected, "second run");
}

#[test]
fn vue_scripts_and_templates_keep_the_comma() {
    check(
        "input.vue",
        r#"<script setup lang="ts">
const copy = <T>(items: T[]): T[] => [...items]
const value = <T = any>() => current as T
const named = <T extends string>(items: T[]) => items
function plain<T>(items: T[]) {}
</script>

<template>
  <a :sort="<T,>(items: T[]) => items" />
</template>
"#,
        r#"<script setup lang="ts">
const copy = <T,>(items: T[]): T[] => [...items];
const value = <T = any,>() => current as T;
const named = <T extends string>(items: T[]) => items;
function plain<T>(items: T[]) {}
</script>

<template>
  <a :sort="<T,>(items: T[]) => items" />
</template>
"#,
    );
}

#[test]
fn svelte_scripts_keep_the_comma() {
    check(
        "input.svelte",
        r#"<script lang="ts">
  const copy = <T>(items: T[]): T[] => [...items];
  const named = <T extends string>(items: T[]) => items;
</script>
"#,
        r#"<script lang="ts">
  const copy = <T,>(items: T[]): T[] => [...items];
  const named = <T extends string>(items: T[]) => items;
</script>
"#,
    );
}

#[test]
fn html_scripts_keep_the_comma() {
    check(
        "input.html",
        r#"<script lang="ts">
  const copy = <T>(items: T[]) => items;
</script>
"#,
        r#"<script lang="ts">
  const copy = <T,>(items: T[]) => items;
</script>
"#,
    );
}

#[test]
fn typescript_files_have_no_comma() {
    check(
        "input.ts",
        "const copy = <T>(items: T[]) => items;
",
        "const copy = <T>(items: T[]) => items;
",
    );
}
