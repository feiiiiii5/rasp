use std::process::Command;

const CASES: &[(&str, &str)] = &[
    ("{\n  # none\n}\n", "{\n  # none\n}\n"),
    ("[\n  # none\n]\n", "[\n  # none\n]\n"),
    (
        "a: {\n  # one\n  # two\n  }\n",
        "a: {\n    # one\n    # two\n  }\n",
    ),
    ("a: [\n  # none\n  ]\n", "a: [\n    # none\n  ]\n"),
    ("a: {b: 1,\n  # x\n  }\n", "a: {\n    b: 1,\n    # x\n  }\n"),
];

#[test]
fn a_flow_collection_with_only_comments_gets_no_comma() {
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
