#![cfg(feature = "js")]

use std::io::Write as _;
use std::process::{Command, Stdio};

fn rasp(text: &str) -> std::process::Output {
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
    child.wait_with_output().unwrap()
}

#[test]
fn an_element_ends_where_svelte_ends_it() {
    for (source, expected) in [
        (
            "<p><em>x <a href=\"b\">y</em> z</p>\n",
            "<p><em>x <a href=\"b\">y</a></em> z</p>\n",
        ),
        (
            "<ul><li>a <b>c</li></ul>\n",
            "<ul><li>a <b>c</b></li></ul>\n",
        ),
        (
            "<ul>\n  <li>a\n  <li>b\n</ul>\n",
            "<ul>\n  <li>a</li>\n  <li>b</li>\n</ul>\n",
        ),
        (
            "<div>\n  <p>a\n  <div>b</div>\n</div>\n",
            "<div>\n  <p>a</p>\n  <div>b</div>\n</div>\n",
        ),
        (
            "{#if a}\n  <ul>\n    <li>b\n  </ul>\n{/if}\n",
            "{#if a}\n  <ul>\n    <li>b</li>\n  </ul>\n{/if}\n",
        ),
    ] {
        let first = rasp(source);
        assert_eq!(String::from_utf8_lossy(&first.stdout), expected, "{source}");
        let second = rasp(expected);
        assert_eq!(
            String::from_utf8_lossy(&second.stdout),
            expected,
            "second run"
        );
    }
}

#[test]
fn an_element_that_svelte_refuses_is_refused() {
    for source in [
        "<div><Card>a</div>\n",
        "<div>{#if a}<b>c</div>{/if}\n",
        "<div>{#if a}<b>c{/if}</div>\n",
        "<p>a<div>b</div></p>\n",
        "<div>a\n",
    ] {
        assert!(!rasp(source).status.success(), "{source}");
    }
}
