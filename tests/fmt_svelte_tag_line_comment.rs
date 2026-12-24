#![cfg(all(feature = "markup", feature = "js"))]

use std::io::Write as _;
use std::process::{Command, Stdio};

fn rasp(config: &str, text: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(".prettierrc"), config).unwrap();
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
    check_with("{}", source, expected);
}

fn check_with(config: &str, source: &str, expected: &str) {
    assert_eq!(rasp(config, source), expected);
    assert_eq!(rasp(config, expected), expected, "second run");
}

#[test]
fn a_line_comment_alone_in_a_tag_ends_its_line() {
    check(
        "<div // note
>text</div>
<Panel // note
>text</Panel>
",
        "<div
  // note
>
  text
</div>
<Panel
  // note
>
  text
</Panel>
",
    );
}

#[test]
fn a_line_comment_after_an_attribute_ends_its_line() {
    check(
        r#"<div class="a" // last
><p>text</p></div>
<div class="a" // why
  id="b">text</div>
<Panel // why
  {open}>text</Panel>
"#,
        r#"<div
  class="a" // last
>
  <p>text</p>
</div>
<div
  class="a"
  // why
  id="b"
>
  text
</div>
<Panel
  // why
  {open}
>
  text
</Panel>
"#,
    );
}

#[test]
fn a_line_comment_before_the_end_of_a_self_closing_tag_ends_its_line() {
    check(
        "<Panel // why
/>
<Panel {open} // last
/>
<input // why
/>
",
        "<Panel
  // why
/>
<Panel
  {open} // last
/>
<input
  // why
/>
",
    );
}

#[test]
fn line_comments_on_their_own_lines_keep_them() {
    check(
        r#"<div class="a"
  // own
>text</div>
<div class="a" /* b */ // own
>text</div>
<div // own
  // two
>text</div>
<div class="a" // two
  // three
  >text</div>
"#,
        r#"<div
  class="a"
  // own
>
  text
</div>
<div
  class="a" /* b */ // own
>
  text
</div>
<div
  // own
  // two
>
  text
</div>
<div
  class="a" // two
  // three
>
  text
</div>
"#,
    );
}

#[test]
fn a_block_comment_stays_on_its_line() {
    check(
        r#"<div /* note */>text</div>
<Panel {open} /* note */ />
<div class="a" /* one */ // two
>text</div>
"#,
        r#"<div /* note */>text</div>
<Panel {open} /* note */ />
<div
  class="a" /* one */ // two
>
  text
</div>
"#,
    );
}

#[test]
fn a_last_line_comment_stays_in_the_tag_with_the_bracket_on_the_same_line() {
    check_with(
        r#"{ "bracketSameLine": true }"#,
        r#"<div class="a" // last
>text</div>
<div class="a" // why
  id="b">text</div>
"#,
        r#"<div
  class="a" // last
>
  text
</div>
<div
  class="a"
  // why
  id="b">
  text
</div>
"#,
    );
}
