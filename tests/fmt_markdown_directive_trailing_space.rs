#![cfg(feature = "js")]

use std::path::Path;
use std::process::Command;

const NAME: &str = "guide.md";

const CASES: &[(&str, &str, &str)] = &[
    (
        "{}",
        "::: a \nText.\n::: \n\nText.\n",
        "::: a\nText.\n:::\n\nText.\n",
    ),
    (
        "{}",
        "::: a \n\nText.\n\n:::\t\n",
        "::: a\n\nText.\n\n:::\n",
    ),
    (
        "{}",
        ":::: a \n::: b \nText.\n::: \n:::: \n",
        ":::: a\n::: b\nText.\n:::\n::::\n",
    ),
    ("{}", "::: a  \nText.\n:::\n", "::: a  \nText.\n:::\n"),
    ("{}", "::: a  \n:::\n", "::: a  \n:::\n"),
    ("{}", "::: a  \n", "::: a\n"),
    ("{}", "a  \t\n::: b\nc\n:::\n", "a\n::: b\nc\n:::\n"),
    ("{}", "::: a\n::: b  \n:::\n", "::: a\n::: b  \n:::\n"),
    (
        "{}",
        "::: a\nb\n:::  \n::: c\nd\n:::\n",
        "::: a\nb\n:::  \n::: c\nd\n:::\n",
    ),
    ("{}", "a  \n::: b\nc\n:::\n", "a  \n::: b\nc\n:::\n"),
    ("{}", "::: a  \n[b]: c\n:::\n", "::: a  \n[b]: c\n:::\n"),
    (
        "{}",
        "- ::: a  \n  10. b\n  :::\n",
        "- ::: a  \n  10. b\n  :::\n",
    ),
    (
        "{}",
        "- ::: a  \n  1. b\n  :::\n",
        "- ::: a\n  1. b\n     :::\n",
    ),
    ("{}", "::: a  \n<b>\n:::\n", "::: a  \n<b>\n:::\n"),
    (
        "{}",
        "::: a  \nText\n===\n\n:::\n",
        "::: a  \nText\n===\n\n:::\n",
    ),
    (
        "{}",
        "::: a   \n\nText.\n\n:::\n",
        "::: a\n\nText.\n\n:::\n",
    ),
    (
        "{}",
        "- a\n\n  ::: b \n  Text.\n  ::: \n",
        "- a\n\n  ::: b\n  Text.\n  :::\n",
    ),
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
fn a_directive_line_loses_its_trailing_space() {
    for (config, source, expected) in CASES {
        assert_formats(config, source, expected);
    }
}
