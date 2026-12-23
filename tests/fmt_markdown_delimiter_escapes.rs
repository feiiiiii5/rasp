#![cfg(feature = "js")]

use std::path::Path;
use std::process::Command;

const NAME: &str = "guide.md";

const CASES: &[(&str, &str, &str)] = &[
    ("{}", "*a ** b*\n", "_a ** b_\n"),
    ("{}", "_a `x`**b_\n", "_a `x`**b_\n"),
    ("{}", "_a **b_\n", "_a \\**b_\n"),
    ("{}", "_**c [**d](e) f**_\n", "_**c [**d](e) f**_\n"),
    ("{}", "**[__b**\n", "**[\\__b**\n"),
    ("{}", "**a_**\n", "**a_**\n"),
    ("{}", "**a*b**\n", "**a\\*b**\n"),
    (
        "{}",
        "_私たちは**{能力}**が**{利用者}**の_\n",
        "_私たちは**{能力}**が**{利用者}**の_\n",
    ),
    (
        "{}",
        "> *[**Typing\n> ** - a](b) c*\n",
        "> _[**Typing\n> ** - a](b) c_\n",
    ),
    ("{}", "*\\*\\*a*\n", "_\\*\\*a_\n"),
    ("{}", "*a_b_c*\n", "_a_b_c_\n"),
    ("{}", "*a **b c** d*\n", "_a **b c** d_\n"),
    ("{}", "*a [b](c)__d*\n", "_a [b](c)\\_\\_d_\n"),
    ("{}", "_a\n**b_\n", "_a\n\\**b_\n"),
    ("{}", "_中**a_\n", "_中**a_\n"),
    ("{}", "_a**，b_\n", "_a\\**，b_\n"),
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
fn literal_delimiters_are_escaped_where_prettier_escapes_them() {
    for (config, source, expected) in CASES {
        assert_formats(config, source, expected);
    }
}

#[test]
fn a_literal_delimiter_at_the_edge_of_emphasis_stays_inside() {
    for (source, expected) in [
        ("__required*__ field\n", "**required\\*** field\n"),
        ("*foo_* x\n", "_foo\\__ x\n"),
        ("__a^*__\n", "**a^\\***\n"),
        ("__*a__\n", "**\\*a**\n"),
        ("__**b__\n", "**\\*\\*b**\n"),
        ("***a***\n", "_**a**_\n"),
        ("***a** b*\n", "_**a** b_\n"),
        ("*a **b***\n", "_a **b**_\n"),
    ] {
        assert_formats("{}", source, expected);
    }
}
