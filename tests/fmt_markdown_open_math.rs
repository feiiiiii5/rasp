use std::process::Command;

fn formatted(source: &str) -> String {
    let project = tempfile::tempdir().unwrap();
    let path = project.path().join("a.md");
    std::fs::write(&path, source).unwrap();
    let mut runs = Vec::new();
    for _ in 0..2 {
        let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
            .args(["fmt", "--no-cache", "a.md"])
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
fn a_math_block_without_an_end_gets_none() {
    for source in [
        "a\n\n$$\nb\n",
        "$$ language\nb\n\n* c\n",
        "> $$\n> a\n\nb\n",
        "> $$\n\\a\n$$\n\nb\n",
        "> $$\n> \\a\n$$\nb\n",
        "- $$\n\\a\n$$\n\nb\n",
        "- a\n  $$\n  b\n$$\n\nc\n",
        "> - $$\n>   a\n> $$\n> b\n",
        "$$$\na\n$$\n",
        "a\n\n$$\n",
        "> $$\n\nb\n",
    ] {
        assert_eq!(formatted(source), source);
    }
}

#[test]
fn a_math_block_with_an_end_is_formatted() {
    for (source, expected) in [
        ("$$\na\n$$\n\n* b\n", "$$\na\n$$\n\n- b\n"),
        ("$$$\na\n$$$\n", "$$\na\n$$\n"),
        (
            "* a\n\n  $$\n  b\n  $$\n* c\n",
            "- a\n\n  $$\n  b\n  $$\n\n- c\n",
        ),
        (">$$\n>a\n>$$\n\n*b*\n", "> $$\n> a\n> $$\n\n_b_\n"),
    ] {
        assert_eq!(formatted(source), expected);
    }
}
