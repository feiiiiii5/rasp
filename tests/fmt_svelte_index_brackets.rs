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

#[test]
fn an_indexed_object_or_spread_does_not_become_an_array() {
    for source in [
        "<A\n  b={{\n    c: 1, // d\n    e: 2,\n  }[f]}\n/>\n",
        "<A\n  {...{\n    c: 1, // d\n    e: 2,\n  }[f]}\n/>\n",
        "<A\n  {...b.map((c) => {\n    return c;\n  })[0]}\n/>\n",
        "<p>\n  {{\n    c: 1, // d\n    e: 2,\n  }[f]}\n</p>\n",
        "<A b={{ c: 1, e: 2 }[f]} {...g[0]} />\n",
        "<A {...[b, c][0]} d={[e, f]} />\n",
        "<A\n  {...[\n    b, // c\n    d,\n  ]}\n/>\n",
        "<A\n  {...[\n    b, // c\n    d,\n  ][0]}\n/>\n",
    ] {
        assert_eq!(rasp(source), source);
    }
}
