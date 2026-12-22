#![cfg(feature = "js")]

use std::process::Command;

const CASES: &[(&str, &str, &str)] = &[
    (
        "call.less",
        "each(@l, .(@v) {a{b:c}})\neach(@l, .(@v) {a{b:c}})",
        "each(@l, .(@v) {a{b:c}});\neach(@l, .(@v) {a{b:c}});\n",
    ),
    (
        "rule.less",
        "each(range(2), .(@v, @k) {a{b:\"})\\\"\"}})\n\nc{d:e}",
        "each(range(2), .(@v, @k) {a{b:\"})\\\"\"}});\n\nc {\n  d: e;\n}\n",
    ),
    (
        "nested.less",
        "a{each(@l, .(@v) {b:url(http://c.d)}) // e\nf:g}",
        "a {\n  each(@l, .(@v) {b:url(http://c.d)}); // e\n  f: g;\n}\n",
    ),
    (
        "comment.less",
        "each(@l, .(@v) {a{b:c}/* }) */ // })\n}) @d: e;",
        "each(@l, .(@v) {a{b:c}/* }) */ // })\n});\n@d: e;\n",
    ),
    (
        "semicolon.less",
        "a{each(@l, .(@v) {b:c});each(@l, .(@v) {b:c}) }",
        "a {\n  each(@l, .(@v) {b:c});\n  each(@l, .(@v) {b:c});\n}\n",
    ),
];

#[test]
fn a_call_with_a_mixin_needs_no_semicolon() {
    let project = tempfile::tempdir().unwrap();
    for (name, source, _) in CASES {
        std::fs::write(project.path().join(name), source).unwrap();
    }
    for run in ["first", "second"] {
        let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
            .args(["fmt", "--no-cache"])
            .current_dir(project.path())
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        for (name, source, expected) in CASES {
            assert_eq!(
                std::fs::read_to_string(project.path().join(name)).unwrap(),
                *expected,
                "{run} run of {source:?}"
            );
        }
    }
}
