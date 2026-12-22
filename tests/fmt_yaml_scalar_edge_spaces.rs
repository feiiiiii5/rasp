#![cfg(feature = "js")]

use std::process::Command;

const CASES: &[&str] = &[
    "a: b\u{a0}\n  c\n",
    "a: b\n  \u{a0}c\n",
    "a: \"b\u{a0}\n  c\"\n",
    "a: \"b\n  \u{3000}c\"\n",
    "a: \"b\u{85}\n  c\"\n",
];

#[test]
fn a_no_break_space_at_a_line_edge_of_a_scalar_is_kept() {
    let project = tempfile::tempdir().unwrap();
    let path = project.path().join("a.yaml");
    for source in CASES {
        std::fs::write(&path, source).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
            .args(["fmt", "--no-cache", "a.yaml"])
            .current_dir(project.path())
            .output()
            .unwrap();
        assert!(output.status.success(), "{source:?}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), *source);
    }
}
