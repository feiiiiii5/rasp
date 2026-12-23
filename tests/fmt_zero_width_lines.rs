use std::process::Command;

const CASES: &[(&str, &str, &str)] = &[
    ("a.md", "a\n\n\u{200b}\n\nb\n", "a\n\n\u{200b}\n\nb\n"),
    ("a.md", "a\n\u{200b}\nb\n", "a\n\u{200b}\nb\n"),
    ("a.md", "\u{ad}\nx\n", "\u{ad}\nx\n"),
    ("a.md", "\u{301}\nx\n", "\u{301}\nx\n"),
    (
        "a.graphql",
        "\"\"\"\n\u{200b}\nx\n\"\"\"\ntype A{a:Int}\n",
        "\"\"\"\n\u{200b}\nx\n\"\"\"\ntype A {\n  a: Int\n}\n",
    ),
];

#[test]
fn a_line_of_zero_width_characters_keeps_its_line_break() {
    for (name, source, expected) in CASES {
        let project = tempfile::tempdir().unwrap();
        let path = project.path().join(name);
        std::fs::write(&path, source).unwrap();
        for run in ["first", "second"] {
            let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
                .args(["fmt", "--no-cache", name])
                .current_dir(project.path())
                .output()
                .unwrap();
            assert!(output.status.success(), "{source:?}");
            assert_eq!(
                std::fs::read_to_string(&path).unwrap(),
                *expected,
                "{run} run of {source:?}"
            );
        }
    }
}
