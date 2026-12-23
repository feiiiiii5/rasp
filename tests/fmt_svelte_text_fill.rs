#![cfg(feature = "js")]

use std::io::Write as _;
use std::process::{Command, Stdio};

fn rasp(text: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".git")).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "--stdin-filepath", "input.svelte"])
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
fn words_after_an_element_fill_the_line() {
    check(
        "<p>
  Some words of a sentence that go on until <code>aaaaaaaa</code> and then shareable
  components, but with different data types and column names.
</p>
",
        "<p>
  Some words of a sentence that go on until <code>aaaaaaaa</code> and then shareable
  components, but with different data types and column names.
</p>
",
    );
}

#[test]
fn a_word_after_an_expression_may_go_past_the_width() {
    check(
        "<div>
  {#if first}one{/if}
  ({firstAmount.toLocaleString()} of {secondAmountOfAll.toLocaleString()} rows fetched)
  <div>two</div>
</div>
",
        "<div>
  {#if first}one{/if}
  ({firstAmount.toLocaleString()} of {secondAmountOfAll.toLocaleString()} rows fetched)
  <div>two</div>
</div>
",
    );
}

#[test]
fn text_between_blocks_keeps_its_blank_lines() {
    check(
        "<section>
  <h2>Title</h2>

  A long line of plain words between two block elements that does not fit on one line at all.
  <div>one</div> tail words, then more words after the block element that also go past the end.

  <div>two</div>
</section>
",
        "<section>
  <h2>Title</h2>

  A long line of plain words between two block elements that does not fit on one
  line at all.
  <div>one</div>
  tail words, then more words after the block element that also go past the end.

  <div>two</div>
</section>
",
    );
}

#[test]
fn blocks_that_touch_stay_together() {
    check(
        r#"<div>{#if first}<span>one</span>{/if}{#if second}<span class="wide-name-of-a-class">two</span>{/if}</div>
"#,
        r#"<div>
  {#if first}<span>one</span>{/if}{#if second}<span
      class="wide-name-of-a-class"
    >
      two
    </span>{/if}
</div>
"#,
    );
}

#[test]
fn a_space_between_text_and_an_inline_element_is_kept_after_a_block() {
    check(
        "<section>\n  <div>one</div> tail words <b>two</b>, more\n</section>\n",
        "<section>\n  <div>one</div>\n  tail words <b>two</b>, more\n</section>\n",
    );
}
