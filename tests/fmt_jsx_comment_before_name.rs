use std::process::Command;

const CASES: &[(&str, &str)] = &[
    (
        "x = (<b><\n/**/u/></b>);\n",
        "x = (\n  <b>\n    < /**/ u />\n  </b>\n);\n",
    ),
    (
        "x = (</*a*/h b=\"c\">d</h>);\n",
        "x = < /*a*/ h b=\"c\">d</h>;\n",
    ),
    (
        "x = (<//a\nh/>);\n",
        "x = (\n  <\n    //a\n    h\n  />\n);\n",
    ),
    (
        "x = (<//a\nh>d</h>);\n",
        "x = (\n  <\n    //a\n    h\n  >\n    d\n  </h>\n);\n",
    ),
    (
        "x = (<//a\nh b=\"c\">d</h>);\n",
        "x = (\n  <\n    //a\n    h\n    b=\"c\"\n  >\n    d\n  </h>\n);\n",
    ),
    (
        "x = (<\n//a\n/*b*/ h<T> c={d} e/>);\n",
        "x = (\n  <\n    //a\n    /*b*/ h<T>\n    c={d}\n    e\n  />\n);\n",
    ),
    (
        "x = (<b>< /*a*/>d</></b>);\n",
        "x = (\n  <b>\n    < /*a*/>d</>\n  </b>\n);\n",
    ),
];

#[test]
fn a_comment_between_the_angle_bracket_and_the_name_stays_valid() {
    for (source, expected) in CASES {
        let project = tempfile::tempdir().unwrap();
        let path = project.path().join("a.tsx");
        std::fs::write(&path, source).unwrap();
        for run in ["first", "second"] {
            let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
                .args(["fmt", "--no-cache", "a.tsx"])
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
