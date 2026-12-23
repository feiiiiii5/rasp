use std::process::Command;

const CASES: &[(&str, &str)] = &[
    ("{{ a }}  \nb\n", "{{ a }}  \nb\n"),
    ("{{< a >}}    \nb\n", "{{< a >}}  \nb\n"),
    ("b  \n{% a %}  \nc  \nd\n", "b  \n{% a %}  \nc  \nd\n"),
    ("{{ a }}  \n{{ b }}  \nc\n", "{{ a }}  \n{{ b }}  \nc\n"),
    ("-  {{ a }}  \n   b\n", "- {{ a }}  \n  b\n"),
    (">  {{ a }}  \n> b\n", "> {{ a }}  \n> b\n"),
    ("{{ a }} \nb\n", "{{ a }}\nb\n"),
    ("{{ a }}  \n\nb\n", "{{ a }}\n\nb\n"),
    ("{{ a }}  \n", "{{ a }}\n"),
    ("{{ a }}  \n# b\n", "{{ a }}\n# b\n"),
];

#[test]
fn a_hard_break_beside_a_template_tag_stays() {
    let project = tempfile::tempdir().unwrap();
    let path = project.path().join("a.md");
    for (source, expected) in CASES {
        std::fs::write(&path, source).unwrap();
        for run in ["first", "second"] {
            let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
                .args(["fmt", "--no-cache", "a.md"])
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
