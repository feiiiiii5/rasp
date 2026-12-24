#![cfg(all(feature = "markup", feature = "js"))]

use std::process::Command;

fn format(text: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".git")).unwrap();
    let path = dir.path().join("a.svelte");
    std::fs::write(&path, text).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "--no-cache", "a.svelte"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{text}: {}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    std::fs::read_to_string(path).unwrap()
}

#[test]
fn quotes_and_brackets_in_strings_and_comments_do_not_end_an_expression() {
    for text in [
        "<button\n  onclick={() => {\n    // don't stop\n    go();\n  }}\n>\n  Go\n</button>\n",
        "<A\n  on:click={() => {\n    /* a `quoted } word */\n    go();\n  }}\n/>\n",
        "{#each items as item (item.name + \")\")}<b>{item}</b>{/each}\n",
        "{#each items as { a = \"}\" }}<b>{a}</b>{/each}\n",
        "{#await a ? thenable : catchable}<i>w</i>{:then value}{value}{/await}\n",
        "{#await load(\"} then x\") then value}{value}{/await}\n",
        "{#if a}\n  {/* it's here */ b}\n  <p>c</p>\n{/if}\n",
        "<p>{a.replace(/[}'\"]/g, \"\")} it's</p>\n",
    ] {
        assert_eq!(format(text), text);
        let windows = text.replace('\n', "\r\n");
        assert_eq!(format(&windows), text);
        let marked = format!("\u{feff}{}", text.trim_end());
        assert_eq!(format(&marked), format!("\u{feff}{text}"));
    }
}

#[test]
fn an_expression_without_an_end_is_refused() {
    for text in ["<p>{a", "<p>{a /* }</p>", "<p>{`a}</p>", "{#each a"] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.svelte");
        std::fs::write(&path, text).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
            .args(["fmt", "--no-cache", "a.svelte"])
            .current_dir(dir.path())
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{text}");
        assert_eq!(std::fs::read_to_string(path).unwrap(), text);
    }
}

#[test]
fn a_byte_order_mark_stays_at_the_start() {
    let text = "\u{feff}<p>a</p>\n<script>\n  let b;\n</script>\n";
    let expected = "\u{feff}<script>\n  let b;\n</script>\n\n<p>a</p>\n";
    assert_eq!(format(text), expected);
    assert_eq!(format(expected), expected);
}
