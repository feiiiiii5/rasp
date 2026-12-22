#![cfg(feature = "js")]

use std::io::Write as _;
use std::process::{Command, Stdio};

const BEFORE: &[&str] = &[
    "const style = `\n<style>\n  b { /* c */ }\n</style>\n`;",
    "const text = `\na */ b\n  c\n`;",
    "const text = `\n${\"*/\"}\n  c\n`;",
    "const text = `\n${a.replace(/`/g, \"\")}\n  c\n`;",
    "const text = `\n${a.map(\n  (x) => `\n<i>${x}</i>\n`,\n)}\n  c\n`;",
    "const text = `\na\n  ${b.map((x) => {\n    return x;\n  })}\n`;",
    "const text = `a${b.map((x) => {\n      return x;\n    })}\n  c`;",
    "const text = `\na${b.map((x) => {\n      return x;\n    })}\n  c`;",
    "const end = \"*/\";",
    "const start = \"/*\";",
    "const tick = /`/;",
    "const quote = /'/;",
    "const either = /[/`]/;",
    "const escaped = /\\/`/;",
    "const half = a / b; // `",
    "if (a) /`/.test(a);",
    "const list = [/`/, 1 / 2];",
    "const many = a / b / \"`\";",
    "const none = {}; /* { */",
    "/* a /* b */",
    "/* it's a ` */",
    "/* see https://example.com */",
    "/* {\n   ` */",
    "// it's a `",
    "return /`/.test(a);",
    "const long =\n      \"a \\\nb \\\n  c\";",
];

fn rasp(name: &str, text: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".git")).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "--stdin-filepath", name])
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

fn script(before: &str) -> String {
    let mut lines = vec!["<script>".to_owned(), "  function f(a, b) {".to_owned()];
    let mut raw = false;
    for line in before.split('\n') {
        lines.push(if raw {
            line.to_owned()
        } else {
            format!("    {line}")
        });
        raw = true;
    }
    for line in [
        "    const last = `",
        "one",
        "  two",
        "`;",
        "    return last;",
        "  }",
        "</script>",
        "",
    ] {
        lines.push(line.to_owned());
    }
    lines.join("\n")
}

#[test]
fn a_template_literal_in_a_svelte_script_keeps_its_lines() {
    let mut wrong = Vec::new();
    for before in BEFORE {
        let source = script(before);
        let formatted = rasp("a.svelte", &source);
        if formatted != source {
            wrong.push(format!("source:\n{source}rasp:\n{formatted}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn a_template_literal_in_an_expression_keeps_its_lines() {
    for (name, source) in [
        (
            "a.svelte",
            "<p\n  class={f(\"*/\", () => {\n    const last = `\none\n  two\n`;\n    return last;\n  })}\n>\n  a\n</p>\n",
        ),
        (
            "a.vue",
            "<template>\n  <p\n    :class=\"\n      f(/`/, () => {\n        const last = `\none\n  two\n`;\n        return last;\n      })\n    \"\n  >\n    a\n  </p>\n</template>\n",
        ),
    ] {
        assert_eq!(rasp(name, source), source);
    }
}
