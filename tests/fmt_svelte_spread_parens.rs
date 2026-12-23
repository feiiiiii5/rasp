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
fn a_spread_drops_the_parentheses_it_does_not_need() {
    check(
        r#"<script lang="ts">
  let { rest, load, a, b } = $props();
</script>

<Panel {...(rest as Props)} />
<Panel {...(rest as unknown as Props)} />
<Panel {...(rest satisfies Props)} />
<Panel {...({ a: 1 } as Props)} />
<Panel {...(a ? b : rest)} />
<Panel {...(await load())} />
"#,
        r#"<script lang="ts">
  let { rest, load, a, b } = $props();
</script>

<Panel {...rest as Props} />
<Panel {...rest as unknown as Props} />
<Panel {...rest satisfies Props} />
<Panel {...{ a: 1 } as Props} />
<Panel {...a ? b : rest} />
<Panel {...await load()} />
"#,
    );
}

#[test]
fn a_spread_keeps_the_parentheses_that_change_its_meaning() {
    check(
        r#"<Panel {...(a, b)} />
<Panel {...(() => a)()} />
<Panel {...(a ?? b).c(d)} />
<Panel {...rest} {...get("a")} />
"#,
        r#"<Panel {...(a, b)} />
<Panel {...(() => a)()} />
<Panel {...(a ?? b).c(d)} />
<Panel {...rest} {...get("a")} />
"#,
    );
}
