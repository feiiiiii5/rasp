#![cfg(feature = "js")]

use std::path::Path;
use std::process::Command;

const NAME: &str = "guide.md";

const CASES: &[(&str, &str, &str)] = &[
    ("{}", "::: a\n> b\n\n:::\n", "::: a\n\n> b\n\n:::\n"),
    (
        "{}",
        "::: a\n```js\nb();\n```\n:::\n",
        "::: a\n\n```js\nb();\n```\n\n:::\n",
    ),
    (
        "{}",
        "::: a\n# b\n[c]: d\n:::\n",
        "::: a\n\n# b\n\n[c]: d\n\n:::\n",
    ),
    (
        "{}",
        "- ::: a\n  # b\n\n  # c\n  :::\n",
        "- ::: a\n\n  # b\n\n  # c\n\n  :::\n",
    ),
    (
        "{}",
        "::: a\n- b\n- c\n\n:::\n",
        "::: a\n\n- b\n- c\n\n:::\n",
    ),
    ("{}", "::: a\n1. b\n\n:::\n", "::: a\n\n1. b\n\n:::\n"),
    ("{}", "::: a\n# B\n:::\n", "::: a\n\n# B\n\n:::\n"),
    (
        "{}",
        "::: a\n| b   |\n| --- |\n| c   |\n\n:::\n",
        "::: a\n\n| b   |\n| --- |\n| c   |\n\n:::\n",
    ),
    ("{}", "::: a\n***\n:::\n", "::: a\n\n---\n\n:::\n"),
    ("{}", "::: a\nText.\n:::\n", "::: a\nText.\n:::\n"),
    ("{}", "::: a\n\nText.\n\n:::\n", "::: a\n\nText.\n\n:::\n"),
    ("{}", "::: a\n<p>b</p>\n\n:::\n", "::: a\n<p>b</p>\n\n:::\n"),
    (
        "{}",
        "::: a\n$$\nb\n$$\n:::\n",
        "::: a\n\n$$\nb\n$$\n\n:::\n",
    ),
    (
        "{}",
        "::: a\n\n:::: b\nText.\n\n```js\nc();\n```\n::::\n\n:::\n",
        "::: a\n\n:::: b\nText.\n\n```js\nc();\n```\n\n::::\n\n:::\n",
    ),
];

const DEEP_FENCES: &[(&str, &str)] = &[
    (
        "1.\t```md\n\t:::\n\t```\n2.\ta\n",
        "1.  ```md\n    :::\n    ```\n2.  a\n",
    ),
    (
        "-\t<div>\n\n\t<p>\n\t:::\n\t</p>\n",
        "-   <div>\n\n    <p>\n    :::\n    </p>\n",
    ),
    ("1.\ta\n\t:::\n", "1.  a\n    :::\n"),
    ("-     a\n      :::\n", "-     a\n      :::\n"),
];

const KEPT: &[(&str, &str)] = &[
    ("{}", "::: a\n\n> b\n:::\n"),
    ("{}", "::: a\n2. b\n\n:::\n"),
    ("{}", "::: a\n    b\n:::\n"),
    ("{}", "::: a\n[b]: c\n:::\n"),
    ("{}", "- ::: a\n  # b\n  :::\n- c\n"),
    ("{}", ":::: a\n\n- b\n\n  ::: c\n  d\n  :::\n\n::::\n"),
    ("{}", "- :::: a\n  ::: b\n  # c\n  :::\n  ::::\n"),
];

fn rasp(root: &Path) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "--no-cache", NAME])
        .current_dir(root)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    std::fs::read_to_string(root.join(NAME)).unwrap()
}

fn assert_formats(config: &str, source: &str, expected: &str) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir_all(root.join(".git")).unwrap();
    std::fs::write(root.join(".prettierrc"), config).unwrap();
    std::fs::write(root.join(NAME), source).unwrap();
    assert_eq!(rasp(root), expected, "{source}");
    assert_eq!(rasp(root), expected, "second run of {source}");
}

#[test]
fn a_block_next_to_a_directive_line_gets_an_empty_line() {
    for (config, source, expected) in CASES {
        assert_formats(config, source, expected);
    }
}

#[test]
fn a_block_next_to_a_directive_line_gets_an_empty_line_only_where_the_meaning_stays() {
    for (config, source) in KEPT {
        assert_formats(config, source, source);
    }
}

#[test]
fn a_fence_line_in_a_list_does_not_end_the_directive_around_it() {
    let quoted = |text: &str| {
        text.lines()
            .map(|line| format!("> {line}").trim_end().to_owned() + "\n")
            .collect::<String>()
    };
    for (source, expected) in DEEP_FENCES {
        let source = format!("::: a\n\n{source}\n:::\n");
        let expected = format!("::: a\n\n{expected}\n:::\n");
        assert_formats("{}", &source, &expected);
        assert_formats("{}", &quoted(&expected), &quoted(&expected));
    }
}

#[test]
fn many_directives_left_open_are_formatted_and_too_deep_ones_refused() {
    for block in [
        "- ::: a\n  b\n",
        "> ::: a\n> b\n\nc\n\n",
        "<!--\n::: a\n-->\n\n",
    ] {
        let source = block.repeat(1500);
        let source = format!("{}\n", source.trim_end());
        assert_formats("{}", &source, &source);
    }
    let dir = tempfile::tempdir().unwrap();
    let source = "::: a\n".repeat(2500);
    std::fs::write(dir.path().join("a.md"), &source).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "--no-cache", "a.md"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    let kept = std::fs::read_to_string(dir.path().join("a.md")).unwrap();
    assert_eq!(kept, source);
}
