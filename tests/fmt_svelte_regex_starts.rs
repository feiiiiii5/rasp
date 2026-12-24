#![cfg(feature = "js")]

use std::io::Write as _;
use std::process::{Command, Stdio};

fn rasp(text: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".git")).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "--stdin-filepath", "a.svelte"])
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
fn a_brace_in_a_regex_does_not_end_the_expression() {
    let source = "<p {.../}/.exec(a)}>{b</}/.exec(c).length}</p>
<p>{() => { if (f) /}/.test(g) }}</p>
<p>{h.if(i) / 2} {(j) / 2}</p>
<p>{this.#if(k) / 2}</p>
";
    let expected = "<p {.../}/.exec(a)}>{b < /}/.exec(c).length}</p>
<p>
  {() => {
    if (f) /}/.test(g);
  }}
</p>
<p>{h.if(i) / 2} {j / 2}</p>
<p>{this.#if(k) / 2}</p>
";
    assert_eq!(rasp(source), expected);
    assert_eq!(rasp(expected), expected, "second run");
}

#[test]
fn a_division_after_a_value_is_no_regex() {
    let source = r#"<script lang="ts"></script>

{#if (a - b) / c > d}<b>{e}</b>{:else if (a + b) / c > d}<i>{e}</i>{/if}
<p>{(f as Array<g>) / h}</p>
"#;
    assert_eq!(rasp(source), source);
    let bare = source.replace("(f as Array<g>) / h", "f as Array<g> / h");
    assert_eq!(rasp(&bare), source);
}

#[test]
fn a_keyword_named_member_stays_a_member_behind_a_comment() {
    for source in [
        "<p>{o. // c\n    for(a) / 2}</p>\n",
        "<p>{o./* c */if(a) / 2}</p>\n",
    ] {
        let formatted = rasp(source);
        assert!(formatted.contains(") / 2}"), "{formatted}");
        assert_eq!(rasp(&formatted), formatted, "second run");
    }
}
