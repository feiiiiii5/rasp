use std::process::Command;

fn formatted(source: &str) -> String {
    let project = tempfile::tempdir().unwrap();
    let path = project.path().join("a.yaml");
    std::fs::write(&path, source).unwrap();
    let mut runs = Vec::new();
    for _ in 0..2 {
        let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
            .args(["fmt", "--no-cache", "a.yaml"])
            .current_dir(project.path())
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{source:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        runs.push(std::fs::read_to_string(&path).unwrap());
    }
    assert_eq!(runs[0], runs[1], "second run of {source:?}");
    runs.swap_remove(0)
}

#[test]
fn a_value_with_indented_comments_below_goes_on_its_own_line() {
    for (source, expected) in [
        (
            "a: null\n  # x\n  # y\nb: 1\n",
            "a:\n  null\n  # x\n  # y\nb: 1\n",
        ),
        ("a: \"\"\n  # x: 1\n", "a:\n  \"\"\n  # x: 1\n"),
        (
            "a: null # t\n  # x\nb: 1\n",
            "a:\n  null # t\n  # x\nb: 1\n",
        ),
        (
            "m:\n  a: false\n\n    # c\n  b: {}\n",
            "m:\n  a:\n    false\n\n    # c\n  b: {}\n",
        ),
        (
            "- a: null\n    # x\n  b: 1\n",
            "- a:\n    null\n    # x\n  b: 1\n",
        ),
        (
            "a: &b null\n  # x\nc: *b\n  # y\n",
            "a:\n  &b null\n  # x\nc:\n  *b\n  # y\n",
        ),
        ("a: {b: 1}\n  # x\nc: 1\n", "a:\n  { b: 1 }\n  # x\nc: 1\n"),
        ("a: [b, c]\n  # x\nc: 1\n", "a:\n  [b, c]\n  # x\nc: 1\n"),
        ("a: b\n  c\n  # x\nc: 1\n", "a:\n  b\n  c\n  # x\nc: 1\n"),
    ] {
        assert_eq!(formatted(source), expected, "{source:?}");
    }
}

#[test]
fn other_comments_leave_the_value_beside_its_key() {
    for source in [
        "a: null\n# x\nb: 1\n",
        "a: null # x\nb: 1\n",
        "a: []\n  # x\nb: 1\n",
        "a: {}\n  # x\nb: 1\n",
        "a: |\n  x\n  # y\nb: 1\n",
        "a:\n  # x\nb: 1\n",
        "- a\n  # x\n- b\n",
        "- a: null\n  # x\n  b: 1\n",
        "a:\n  b: 1\n  # x\nc: 1\n",
        "a: { b: 1 }\nc:\n  - 1\n  # x\n",
    ] {
        assert_eq!(formatted(source), source, "{source:?}");
    }
}
