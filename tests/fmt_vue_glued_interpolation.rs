#![cfg(feature = "js")]

use std::io::Write as _;
use std::process::{Command, Stdio};

fn rasp(name: &str, text: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".git")).unwrap();
    std::fs::write(
        dir.path().join(".prettierrc"),
        "{ \"astroCompressHTML\": \"html\" }\n",
    )
    .unwrap();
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
fn text_glued_to_both_sides_of_an_interpolated_element_breaks_in_the_end_tag() {
    check(
        "a.vue",
        r#"<template>
  <p>No results for "<strong>{{ query }}</strong>"</p>
  <p>a <strong>{{ query }}</strong>b</p>
</template>
"#,
        r#"<template>
  <p>
    No results for "<strong>{{ query }}</strong
    >"
  </p>
  <p>
    a <strong>{{ query }}</strong>b
  </p>
</template>
"#,
    );
}

#[test]
fn an_expression_in_astro_does_not_break_the_end_tag() {
    let source = r#"<div class="meta">
  <span>{f.first}</span><span>{String(i + 1).padStart(2, "0")}</span>
</div>
<p>
  To exercise, email <a href={`mailto:${contact}`}>{contact}</a>. We will not.
</p>
"#;
    check("a.astro", source, source);
}
