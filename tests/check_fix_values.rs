use std::path::Path;
use std::process::Command;

fn fixed(name: &str, text: &str) -> (String, String) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(name);
    std::fs::write(&path, text).unwrap();
    std::fs::write(
        dir.path().join("rasp.toml"),
        "[rules]\nno-smart-quotes = \"warn\"\n",
    )
    .unwrap();
    let out = check(dir.path());
    (std::fs::read_to_string(&path).unwrap(), out)
}

fn check(dir: &Path) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["check", "--fix", "--format", "compact"])
        .current_dir(dir)
        .env("NO_COLOR", "1")
        .env("RASP_NO_CACHE", "1")
        .env_remove("GITHUB_ACTIONS")
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn values_a_program_reads_are_reported_and_kept() {
    for (name, text, rule) in [
        ("a.py", "NOW = \"at \u{2014} now\"\n", "no-em-dash"),
        (
            "b.py",
            "x = y.replace(\"\u{200B}\", \"\")\n",
            "invisible-unicode",
        ),
        (
            "c.py",
            "title = \"\u{201C}quoted\u{201D}\"\n",
            "no-smart-quotes",
        ),
        ("d.ts", "const cut = /a \u{2014} (b)/;\n", "no-em-dash"),
        (
            "e.tsx",
            "const a = <td>{b ?? \"\u{2014}\"}</td>;\n",
            "no-em-dash",
        ),
        (
            "f.yml",
            "names: [north \u{2014} south, east]\n",
            "no-em-dash",
        ),
        ("g.json", "{ \"a\": \"\u{200B}\" }\n", "invisible-unicode"),
        ("h.toml", "a = \"x \u{2014} y\"\n", "no-em-dash"),
        ("i.csv", "1,north \u{2014} south\n", "no-em-dash"),
        (
            "j.html",
            "<option value=\"a \u{2014} b\">a</option>\n",
            "no-em-dash",
        ),
        ("k.sh", "echo a \u{2014} b\n", "no-em-dash"),
    ] {
        let (after, out) = fixed(name, text);
        assert_eq!(after, text, "{name}");
        assert!(out.contains(rule), "{name}: {out}");
    }
}

#[test]
fn text_in_a_yaml_block_is_a_value() {
    let text = "a:\n  - run: |\n      # one \u{2014} two\n\n      log(`#${n}: a \u{2014} b`)\n    b: >- # c\n      x # one \u{2014} two\n";
    let (after, out) = fixed("a.yml", text);
    assert_eq!(after, text, "{out}");
    let (after, _) = fixed(
        "a.yml",
        "a: |\n  x\n# one \u{2014} two\nb: 1 # c \u{2014} d\n",
    );
    assert_eq!(after, "a: |\n  x\n# one, two\nb: 1 # c, d\n");
    let (after, _) = fixed(
        "a.yml",
        "- run: |\n    x\n  # one \u{2014} two\n  b: 1\n- |\n # c \u{2014} d\n",
    );
    assert_eq!(
        after,
        "- run: |\n    x\n  # one, two\n  b: 1\n- |\n # c \u{2014} d\n"
    );
}

#[test]
fn code_links_and_lone_dashes_in_prose_are_kept() {
    for text in [
        "| a | \u{2014} | b |\n",
        "\u{2014} Ada\n",
        "Use `a \u{2014} b` here.\n",
        "See [the notes](notes\u{2014}today.md) and [[Plan \u{2014} May]].\n",
        "```python\nx = \"a \u{2014} b\"\n```\n",
    ] {
        let (after, out) = fixed("a.md", text);
        assert_eq!(after, text, "{out}");
        assert!(out.contains("no-em-dash"), "{out}");
    }
}

#[test]
fn prose_comments_and_stray_characters_in_code_are_fixed() {
    for (name, before, after) in [
        ("a.md", "Fast \u{2014} and small.\n", "Fast, and small.\n"),
        ("a.md", "End\u{2014}here.\n", "End, here.\n"),
        (
            "a.md",
            "**Fast** \u{2014} [small](b.md).\n",
            "**Fast**, [small](b.md).\n",
        ),
        ("a.rst", "Fast \u{2014} and small.\n", "Fast, and small.\n"),
        (
            "a.py",
            "x = 1  # fast \u{2014} small\n",
            "x = 1  # fast, small\n",
        ),
        (
            "a.yml",
            "# fast \u{2014} small\na: 1\n",
            "# fast, small\na: 1\n",
        ),
        ("a.ts", "const z\u{200B} = 1;\n", "const z = 1;\n"),
        (
            "a.ts",
            "const s = \u{201C}hello\u{201D};\n",
            "const s = \"hello\";\n",
        ),
    ] {
        assert_eq!(fixed(name, before).0, after, "{name}");
    }
}
