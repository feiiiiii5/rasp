#![cfg(feature = "js")]

use std::process::Command;

const CASES: &[(&str, &str)] = &[
    ("\u{feff}# one\n", "\u{feff}# one\n"),
    ("\u{feff}\n\n# one\n\n\n# two\n", "\u{feff}# one\n\n# two\n"),
    ("\u{feff}# one\na: 1\n", "\u{feff}# one\na: 1\n"),
    ("\n# one\n", "# one\n"),
];

#[test]
fn a_byte_order_mark_stays_on_the_line_of_the_first_comment() {
    let project = tempfile::tempdir().unwrap();
    let path = project.path().join("a.yaml");
    for (source, expected) in CASES {
        std::fs::write(&path, source).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
            .args(["fmt", "--no-cache", "a.yaml"])
            .current_dir(project.path())
            .output()
            .unwrap();
        assert!(output.status.success(), "{source:?}");
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            *expected,
            "{source:?}"
        );
    }
}
