use std::process::Command;

fn formatted(project: &std::path::Path, source: &str) -> String {
    let path = project.join("a.md");
    std::fs::write(&path, source).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "--no-cache", "a.md"])
        .current_dir(project)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{source:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    std::fs::read_to_string(path).unwrap()
}

#[test]
fn front_matter_ends_only_at_a_line_that_holds_nothing_else() {
    let project = tempfile::tempdir().unwrap();
    for (source, expected) in [
        (
            "---\ntext\n\nHeading\n-------\nmore\n",
            "***\n\ntext\n\nHeading\n-------\n\nmore\n",
        ),
        (
            "---\n\na | b\n---|---\nc | d\n",
            "***\n\n| a   | b   |\n| --- | --- |\n| c   | d   |\n",
        ),
        (
            "---\ntext\n--- c ---\nmore\n",
            "***\n\ntext\n--- c ---\nmore\n",
        ),
        ("+++\ntext\n+++ b\n", "+++\ntext\n+++ b\n"),
        (
            "---\na: |\n  b\n--- c\nd: 1\n---\n*  e\n",
            "---\na: |\n  b\n--- c\nd: 1\n---\n\n- e\n",
        ),
        ("---\na:   1\n---  \n*  e\n", "---\na: 1\n---\n\n- e\n"),
        ("---\na:   1\n...\n*  e\n", "---\na: 1\n...\n\n- e\n"),
        ("+++\na = 1\n+++\n*  e\n", "+++\na = 1\n+++\n\n- e\n"),
    ] {
        let once = formatted(project.path(), source);
        assert_eq!(once, expected, "{source:?}");
        assert_eq!(formatted(project.path(), &once), once, "{source:?}");
    }
}
