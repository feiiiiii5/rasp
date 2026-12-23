#![cfg(feature = "js")]

use std::io::Write as _;
use std::process::{Command, Output, Stdio};

fn format(name: &str, text: &str) -> Output {
    let dir = tempfile::tempdir().unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "--stdin-filepath", name])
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
    child.wait_with_output().unwrap()
}

fn formatted(name: &str, text: &str) -> String {
    let output = format(name, text);
    assert!(
        output.status.success(),
        "{text}{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn a_comma_at_the_end_of_a_value_stays() {
    let source = ":root {
  --shadow: 0 0 1px red,;
  --fonts: Inter, Arial, ;
  --comma: ,;
  --important: Inter,!important;
  font-family: Inter,;
  transition:
    color 1s,
    width 1s,;
}
";
    let expected = ":root {
  --shadow: 0 0 1px red,;
  --fonts: Inter, Arial,;
  --comma: ,;
  --important: Inter, !important;
  font-family: Inter,;
  transition:
    color 1s,
    width 1s,;
}
";
    for name in ["input.css", "input.less"] {
        assert_eq!(formatted(name, source), expected, "{name}");
        assert_eq!(formatted(name, expected), expected, "{name}");
    }
}

#[test]
fn a_comma_that_makes_a_list_stays_in_scss() {
    let source = "$fonts: \"Inter\",;
:root {
  $sizes: 1px,;
  --shadow: 0 0 1px red,;
  --fonts: Inter, Arial, ;
  --comma: ,;
  --important: Inter,!important;
  font-family: Inter,;
}
";
    let expected = "$fonts: \"Inter\",;
:root {
  $sizes: 1px,;
  --shadow: 0 0 1px red,;
  --fonts: Inter, Arial,;
  --comma: ,;
  --important: Inter, !important;
  font-family: Inter;
}
";
    assert_eq!(formatted("input.scss", source), expected);
    assert_eq!(formatted("input.scss", expected), expected);
}

#[test]
fn a_comma_after_the_only_item_changes_nothing_before_it() {
    let source = "$map: (a: b),;
$fonts: \"A Font With A Long Name\" \"Another Font With A Long Name\" \"One More Font\",;
$list: \"Inter\", // c
;
$items: b, c,;
";
    let expected = "$map: (
  a: b,
),;
$fonts: \"A Font With A Long Name\" \"Another Font With A Long Name\"
  \"One More Font\",;
$list: \"Inter\", // c
;
$items: b, c;
";
    assert_eq!(formatted("input.scss", source), expected);
    assert_eq!(formatted("input.scss", expected), expected);
}

#[test]
fn a_comma_at_the_end_of_a_less_variable_is_dropped() {
    let source = "@fonts: Inter,;\n@items: b, c,;\n";
    let expected = "@fonts: Inter;\n@items: b, c;\n";
    assert_eq!(formatted("input.less", source), expected);
    assert_eq!(formatted("input.less", expected), expected);
}

#[test]
fn comments_stay_on_their_side_of_a_last_comma() {
    let source = "a {
  --fonts: a,b,/* c */;
  --shadow: a /* c */,;
  font-family: a,/* c */;
  transition: a 1s, b 1s, /* c */;
  transition: a 1s, b 1s /* c */ , /* d */;
}
";
    let expected = "a {
  --fonts: a, b, /* c */;
  --shadow: a /* c */,;
  font-family: a, /* c */;
  transition:
    a 1s,
    b 1s, /* c */;
  transition:
    a 1s,
    b 1s /* c */, /* d */;
}
";
    for name in ["input.css", "input.less"] {
        assert_eq!(formatted(name, source), expected, "{name}");
        assert_eq!(formatted(name, expected), expected, "{name}");
    }
}
