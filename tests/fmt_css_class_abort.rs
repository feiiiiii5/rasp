#![cfg(feature = "js")]

use std::process::Command;

const REFUSED: &[(&str, &str)] = &[
    ("a.css", ".-1 { a: b }\n"),
    ("a.css", ".-{ a: b }\n"),
    ("a.css", "a:hover .-5 b { a: b }\n"),
    ("a.css", "a { .-1; }\n"),
    ("a.css", ".a:not(.-1) { a: b }\n"),
    ("a.css", "@supports selector(.-1) { a { b: c } }\n"),
    ("a.less", ".-1 { a: b }\n"),
    ("a.less", "a { b: .-1 }\n"),
    ("a.less", "a { .-1(); }\n"),
    ("a.less", ".-@{b} { a: b }\n"),
    ("a.scss", ".-1 { a: b }\n"),
];

const FORMATTED: &[(&str, &str, &str)] = &[
    ("a.css", ".-a{b:c}", ".-a {\n  b: c;\n}\n"),
    ("a.css", ".--1{b:c}", ".--1 {\n  b: c;\n}\n"),
    ("a.css", ".-\\61 b{b:c}", ".-\\61 b {\n  b: c;\n}\n"),
    ("a.css", ".mt-\\.-1{b:c}", ".mt-\\.-1 {\n  b: c;\n}\n"),
    (
        "a.css",
        "/* .-1 { */a{b:\".-1 {\"}",
        "/* .-1 { */\na {\n  b: \".-1 {\";\n}\n",
    ),
    (
        "a.css",
        "a{b:url(c.-1.png)}",
        "a {\n  b: url(c.-1.png);\n}\n",
    ),
    (
        "a.css",
        "a{b:url( \"c.-1.png\")}",
        "a {\n  b: url(\"c.-1.png\");\n}\n",
    ),
    (
        "a.less",
        "// .-1 {\na{b:url(c.-1.png)}",
        "// .-1 {\na {\n  b: url(c.-1.png);\n}\n",
    ),
];

fn rasp(name: &str, source: &str) -> (Option<i32>, String, String) {
    let dir = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let file = dir.path().join(name);
    let sound = dir.path().join("sound.css");
    std::fs::write(&file, source).unwrap_or_else(|error| panic!("{error}"));
    std::fs::write(&sound, "a{b:c;}").unwrap_or_else(|error| panic!("{error}"));
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "."])
        .current_dir(dir.path())
        .output()
        .unwrap_or_else(|error| panic!("{error}"));
    let read = |path| std::fs::read_to_string(path).unwrap_or_else(|error| panic!("{error}"));
    (output.status.code(), read(&file), read(&sound))
}

#[test]
fn a_class_name_that_cannot_be_read_fails_its_file_only() {
    for (name, source) in REFUSED {
        assert_eq!(
            rasp(name, source),
            (
                Some(2),
                (*source).to_owned(),
                "a {\n  b: c;\n}\n".to_owned()
            ),
            "{name}: {source}"
        );
    }
}

#[test]
fn a_dot_and_a_hyphen_elsewhere_are_formatted() {
    for (name, source, formatted) in FORMATTED {
        let (code, text, _) = rasp(name, source);
        assert_eq!(
            (code, text.as_str()),
            (Some(0), *formatted),
            "{name}: {source}"
        );
    }
}
