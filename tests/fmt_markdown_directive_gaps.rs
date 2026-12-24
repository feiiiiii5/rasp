#![cfg(feature = "js")]

use std::path::Path;
use std::process::Command;

const NAME: &str = "guide.md";

const CASES: &[(&str, &str, &str)] = &[
    (
        "{}",
        "#one\n:::tip{to=\"/a#b\"}\nText.\n:::\n\n#two\n:::note\nText.\n:::\n",
        "#one\n:::tip{to=\"/a#b\"}\nText.\n:::\n\n#two\n:::note\nText.\n:::\n",
    ),
    (
        "{}",
        "Text before.\n:::tip\nText.\n:::\nText after.\n",
        "Text before.\n:::tip\nText.\n:::\nText after.\n",
    ),
    (
        "{}",
        "::tabs\n:::item\nText.\n:::\n::\n",
        "::tabs\n:::item\nText.\n:::\n::\n",
    ),
    (
        "{}",
        "# Title\n:::tip\nText.\n:::\n# Next\n",
        "# Title\n\n:::tip\nText.\n:::\n\n# Next\n",
    ),
    (
        "{}",
        "Text before.\n\n:::tip\nText.\n:::\n\nText after.\n",
        "Text before.\n\n:::tip\nText.\n:::\n\nText after.\n",
    ),
    (
        "{}",
        ":::tip\n\n```js\na();\n```\n\n:::\n- a\n",
        ":::tip\n\n```js\na();\n```\n\n:::\n\n- a\n",
    ),
    (
        "{}",
        ":::a\nText.\n:::b\nText.\n:::\nText.\n:::\n",
        ":::a\nText.\n:::b\nText.\n:::\nText.\n:::\n",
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
fn directives_stay_next_to_adjacent_text() {
    for (config, source, expected) in CASES {
        assert_formats(config, source, expected);
    }
}
