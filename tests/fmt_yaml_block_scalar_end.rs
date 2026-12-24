use std::process::Command;

const CASES: &[(&str, &str)] = &[
    ("token:   |\n    abc", "token: |\n  abc"),
    (
        "a:\n    - >\n        abc\n        d",
        "a:\n  - >\n    abc\n    d",
    ),
    ("token:   |-\n    abc", "token: |-\n  abc\n"),
    ("token:   |+\n    abc", "token: |+\n  abc"),
    ("token:   |+\n    abc\n\n    d ", "token: |+\n  abc\n\n  d "),
    ("token:   >+\n    abc", "token: >+\n  abc"),
    ("token:   |+\n    abc\n", "token: |+\n  abc\n"),
    ("token:   |+\n    abc\n\n", "token: |+\n  abc\n\n"),
    ("token:   |+\n    abc\n\n  ", "token: |+\n  abc\n\n"),
    ("token:   |\n    abc\n", "token: |\n  abc\n"),
    ("token:   |\n    abc\n\n\n", "token: |\n  abc\n"),
    ("token:   |\n    abc\n# end", "token: |\n  abc\n# end\n"),
    ("token:   abc", "token: abc\n"),
    ("token:   |", "token: |\n"),
];

#[test]
fn a_block_scalar_at_the_end_of_a_file_gains_no_line_break() {
    for (source, expected) in CASES {
        let project = tempfile::tempdir().unwrap();
        let path = project.path().join("a.yaml");
        std::fs::write(&path, source).unwrap();
        for run in ["first", "second"] {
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
            assert_eq!(
                std::fs::read_to_string(&path).unwrap(),
                *expected,
                "{run} run of {source:?}"
            );
        }
    }
}
