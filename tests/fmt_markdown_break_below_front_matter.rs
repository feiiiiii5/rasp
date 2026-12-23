use std::process::Command;

#[test]
fn a_break_below_front_matter_keeps_its_dashes() {
    for (source, expected) in [
        (
            "---\na: b\n---\n\n---\n\ntext\n",
            "---\na: b\n---\n\n---\n\ntext\n",
        ),
        (
            "+++\na = 1\n+++\n\n***\n\ntext\n",
            "+++\na = 1\n+++\n\n---\n\ntext\n",
        ),
        ("---\n\ntext\n", "***\n\ntext\n"),
    ] {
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
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            expected,
            "{source:?}"
        );
    }
}
