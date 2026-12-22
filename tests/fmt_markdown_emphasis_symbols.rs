use std::process::Command;

fn formatted(source: &str) -> String {
    let project = tempfile::tempdir().unwrap();
    let path = project.path().join("a.md");
    std::fs::write(&path, source).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "--no-cache", "a.md"])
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
fn emphasis_beside_a_symbol_keeps_its_stars() {
    for source in [
        "*a*™ b\n",
        "*a*© b\n",
        "*a*🎉\n",
        "→*a* b\n",
        "*a*→ b\n",
        "b €*a*\n",
        "a：***｜b：***｜c\n",
    ] {
        assert_eq!(formatted(source), source, "{source:?}");
    }
}

#[test]
fn emphasis_beside_punctuation_still_gets_underscores() {
    for (source, expected) in [
        ("*a*。b\n", "_a_。b\n"),
        ("*a*« b\n", "_a_« b\n"),
        ("*a*+b\n", "_a_+b\n"),
        ("(*a*) b\n", "(_a_) b\n"),
        ("*a* 🎉\n", "_a_ 🎉\n"),
    ] {
        assert_eq!(formatted(source), expected, "{source:?}");
    }
}
