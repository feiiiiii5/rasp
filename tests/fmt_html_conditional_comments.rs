#![cfg(feature = "js")]

use std::io::Write as _;
use std::process::{Command, Stdio};

fn format(text: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "--stdin-filepath", "mail.html"])
        .current_dir(dir.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(text.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    String::from_utf8(output.stdout).unwrap()
}

fn assert_formats(source: &str, expected: &str) {
    assert_eq!(format(source), expected);
    assert_eq!(format(expected), expected);
}

#[test]
fn the_end_of_a_conditional_comment_stays_in_one_piece() {
    assert_formats(
        "<!--[if gte mso 9]><style>li { text-indent: -1em; }</style><![endif]-->\n",
        "<!--[if gte mso 9]>
  <style>
    li {
      text-indent: -1em;
    }
  </style>
<![endif]-->
",
    );
}

#[test]
fn a_conditional_comment_between_words_adds_no_space_to_the_page() {
    assert_formats(
        "<p>some text that is long enough to need several lines of output <b>this</b><!--[if mso]><i>one more element</i><![endif]--><b>that</b><!--[if !mso]><!--><b>glued on both sides</b><!--<![endif]--><b>end of it all</b></p>\n",
        "<p>
  some text that is long enough to need several lines of output <b>this</b
  ><!--[if mso]><i>one more element</i>
  <![endif]--><b>that</b><!--[if !mso]><!--><b>glued on both sides</b><!--
  <![endif]--><b>end of it all</b>
</p>
",
    );
}

#[test]
fn a_short_conditional_comment_stays_on_its_line() {
    let page = "<!--[if mso]><table><tr><td><![endif]-->\n<p>a</p>\n<!--[if mso]></td></tr></table><![endif]-->\n<!--[if (gte mso 9)|(IE)]><p>a</p><![endif]-->\n";
    assert_formats(page, page);
}
