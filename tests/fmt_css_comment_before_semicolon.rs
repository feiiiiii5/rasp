#![cfg(feature = "js")]

use std::process::Command;

const CASES: &[(&str, &str, &str)] = &[
    (
        "extend.less",
        "a{&:extend(b)/* c */;d:e}",
        "a {\n  &:extend(b); /* c */\n  d: e;\n}\n",
    ),
    (
        "extend-line.less",
        "a{&:extend(b)// c\n;d:e}",
        "a {\n  &:extend(b); // c\n  d: e;\n}\n",
    ),
    (
        "ruleset.less",
        "a{@b()/* c */;d:e}",
        "a {\n  @b(); /* c */\n  d: e;\n}\n",
    ),
    (
        "each.less",
        "a{each(@l,{d:e})/* c */;}",
        "a {\n  each(@l,{d:e}); /* c */\n}\n",
    ),
    (
        "include.scss",
        "@include a{b:c}/* c */;e{f:g}",
        "@include a {\n  b: c;\n} /* c */\ne {\n  f: g;\n}\n",
    ),
];

#[test]
fn a_comment_before_the_semicolon_is_kept() {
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
