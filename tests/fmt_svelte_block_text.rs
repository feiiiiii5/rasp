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
fn a_block_element_with_only_text_goes_on_one_line_when_it_fits() {
    let source = r#"<div>
  aaa aaa
  b
</div>
<ul>
  <li class="x">
    one
  </li>
  <li>

    two &nbsp;

  </li>
</ul>
{#if open}
  <p>
    aaaaaaaaaaaaaaaaaaaa bbbbbbbbbbbbbbbbbbbbbbbbbb cccccccccccccccccccccc ddddddddd eeeeee
  </p>
{/if}
<svelte:head>
  <title>
    Page
  </title>
</svelte:head>
<svg>
  <text>
    label
  </text>
</svg>
"#;
    let expected = r#"<div>aaa aaa b</div>
<ul>
  <li class="x">one</li>
  <li>two &nbsp;</li>
</ul>
{#if open}
  <p>
    aaaaaaaaaaaaaaaaaaaa bbbbbbbbbbbbbbbbbbbbbbbbbb cccccccccccccccccccccc
    ddddddddd eeeeee
  </p>
{/if}
<svelte:head>
  <title>Page</title>
</svelte:head>
<svg>
  <text> label </text>
</svg>
"#;
    assert_eq!(rasp(source), expected);
    assert_eq!(rasp(expected), expected, "second run");
}

#[test]
fn only_the_title_of_the_page_loses_its_edge_spaces() {
    let source = "\
<svg><title>{t} </title></svg>
<title>{t} </title>
<svelte:head>
  {#if x}<title>{t} </title>{/if}
  <svelte:boundary><title>{t} </title></svelte:boundary>
</svelte:head>
";
    let expected = "\
<svg><title>{t} </title></svg>
<title>{t} </title>
<svelte:head>
  {#if x}<title>{t}</title>{/if}
  <svelte:boundary><title>{t}</title></svelte:boundary>
</svelte:head>
";
    assert_eq!(rasp(source), expected);
    assert_eq!(rasp(expected), expected, "second run");
}
