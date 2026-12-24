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
fn a_broken_ternary_in_text_is_indented_under_its_condition() {
    check(
        r#"<p>
  {open ? "The panel is open and shows its content" : "The panel is closed and shows only its label"}
</p>
{first ? "The first of the three long texts in here" : second ? "The second one of the texts" : "The third"}
"#,
        r#"<p>
  {open
    ? "The panel is open and shows its content"
    : "The panel is closed and shows only its label"}
</p>
{first
  ? "The first of the three long texts in here"
  : second
    ? "The second one of the texts"
    : "The third"}
"#,
    );
}

#[test]
fn broken_expressions_in_tags_keep_their_indentation() {
    check(
        r#"<script>
  let { text, format, parts } = $props();
</script>

{#if text}
  {@const words = text.split(/\n\s*\n/).map((word) => word.trim()).filter((word) => word.length > 3)}
  {@const label = parts.first.value.nested.text === text.first.value.nested.text && format}
  {@html parts.first.value.nested ? format("the first long text", 1) : format("the second one", 2)}
  <p>{words}{label}</p>
{/if}
"#,
        r#"<script>
  let { text, format, parts } = $props();
</script>

{#if text}
  {@const words = text
    .split(/\n\s*\n/)
    .map((word) => word.trim())
    .filter((word) => word.length > 3)}
  {@const label =
    parts.first.value.nested.text === text.first.value.nested.text && format}
  {@html parts.first.value.nested
    ? format("the first long text", 1)
    : format("the second one", 2)}
  <p>{words}{label}</p>
{/if}
"#,
    );
}

#[test]
fn an_expression_that_cannot_be_formatted_keeps_its_indentation_on_every_run() {
    let source = "<p>\n  {first second\n      third\n        fourth}\n</p>\n";
    check(source, source);
}
