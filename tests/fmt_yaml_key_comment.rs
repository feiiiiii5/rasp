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
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    std::fs::read_to_string(&path).unwrap()
}

#[test]
fn an_anchor_or_tag_with_a_comment_stays_on_its_key() {
    for source in [
        "? &a # c\n  b\n: d\n",
        "a:\n  ? &b # c\n    d\n  : e\n",
        "? !!str # c\n  1\n: d\n",
        "? !!str &a # c\n  1\n: d\n",
        "- ? &a # c\n    b\n  : d\n",
    ] {
        assert_eq!(formatted(source), source, "{source:?}");
    }
}

#[test]
fn other_explicit_keys_become_plain_keys() {
    for (source, expected) in [
        ("? &a\n  b\n: d\n", "&a b: d\n"),
        ("? &a b\n: d\n", "&a b: d\n"),
        ("? b\n: d\n", "b: d\n"),
        ("&a # c\nb: d\n", "&a # c\nb: d\n"),
    ] {
        assert_eq!(formatted(source), expected, "{source:?}");
    }
}
