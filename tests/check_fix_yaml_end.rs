use std::process::Command;

fn check_fix(text: &str) -> (String, String) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.yml");
    std::fs::write(&path, text).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["check", "--fix", "--format", "compact"])
        .current_dir(dir.path())
        .env("NO_COLOR", "1")
        .env("RASP_NO_CACHE", "1")
        .env_remove("GITHUB_ACTIONS")
        .output()
        .unwrap();
    (
        std::fs::read_to_string(&path).unwrap(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
    )
}

#[test]
fn a_last_block_keeps_the_line_breaks_that_are_part_of_it() {
    for text in [
        "a: |\n  one\n  two",
        "a: |\r\n  one\r\n  two",
        "a:\n  - > # folded\n    one\n      two\n    three",
        "a: |2\n    one\n\n  two",
        "- run: &x !!str |\n    if a; then\n      b\n    fi",
        "|\n one",
        "a: |+\n  one\n\n\n",
        "a: >2+\n  one\n\n",
    ] {
        let (after, out) = check_fix(text);
        assert_eq!(after, text, "{out}");
        assert!(out.contains("final-newline"), "{out}");
    }
}

#[test]
fn line_breaks_outside_of_a_block_are_fixed() {
    for (before, after) in [
        ("a: 1", "a: 1\n"),
        ("a: |-\n  one", "a: |-\n  one\n"),
        ("a: |\n  one\nb: 2", "a: |\n  one\nb: 2\n"),
        ("a: |\n  one\n\n\n", "a: |\n  one\n"),
        (
            "a:\n  b: |\n    one\n  c:\n    - d",
            "a:\n  b: |\n    one\n  c:\n    - d\n",
        ),
        ("a: \"x |\"\nb: 1\n\n", "a: \"x |\"\nb: 1\n"),
    ] {
        assert_eq!(check_fix(before).0, after);
    }
}
