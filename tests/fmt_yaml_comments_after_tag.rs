use std::process::Command;

fn formatted(source: &str) -> String {
    let project = tempfile::tempdir().unwrap();
    let path = project.path().join("a.yaml");
    std::fs::write(&path, source).unwrap();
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
    std::fs::read_to_string(&path).unwrap()
}

#[test]
fn blank_lines_beside_comments_after_a_tag_or_an_anchor_stay() {
    for source in [
        "!t\n# a\n\n# b\n- x: 1\n",
        "!t\n# a\n# b\n\n- x: 1\n",
        "!t\n# a\n\n# b\n\nx: 1\n",
        "!t # a\n\n- x: 1\n",
        "!t # a\n- x: 1\n",
        "&a\n# a\n\n# b\n[x]\n",
        "&a !t\n# a\n\n# b\ntext\n",
        "k: !t\n  # a\n\n  # b\n\n  x: 1\n",
        "k: !t\n  # a\n\n  # b\n  - x: 1\n",
        "- !t\n  # a\n\n  # b\n  x: 1\n",
        "- !t\n  # a\n\n  # b\n\n  # prettier-ignore\n  x:   1\n",
        "? a\n# c\n\n# d\n\n: b\n",
        "? # x\n\n  # y\n\n  b\n: # z\n\n  # q\n\n  c\n",
    ] {
        assert_eq!(formatted(source), source);
    }
    assert_eq!(
        formatted("!t\n\n# a\n\n\n\n# b\n\n\nx:   1\n"),
        "!t\n# a\n\n# b\n\nx: 1\n"
    );
    assert_eq!(
        formatted("k: &a\n  # a\n\n  x:   1\n"),
        "k: &a # a\n\n  x: 1\n"
    );
}
