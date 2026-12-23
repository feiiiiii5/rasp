#![cfg(feature = "js")]

use std::process::Command;

const CASES: &[(&str, &str)] = &[
    ("p: (0.50 1.0PX 5.0% #FFF)", "p: (0.5 1px 5% #fff)"),
    ("p: mix (red, blue, 0.50)", "p: mix (red, blue, 0.5)"),
    ("p: f((0.50) #FFF)", "p: f((0.5) #fff)"),
    ("p: ('a' 1E3)", "p: (\"a\" 1e3)"),
    ("p: ('a\"b' 1E+3 +.50e-07)", "p: ('a\"b' 1e3 +0.5e-7)"),
    ("p: (a.50 1.50.2 1.0Q 2.0foo)", "p: (a.50 1.50.2 1Q 2foo)"),
    ("grid-area: 1.0 / (2.0)", "grid-area: 1 / (2)"),
    ("p: (url(a.50.png) 0.50)", "p: (url(a.50.png) 0.5)"),
    ("p: (U+0025-00FF, u+4??)", "p: (U+0025-00FF, u+4??)"),
];

#[test]
fn numbers_in_parentheses_print_as_elsewhere() {
    let project = tempfile::tempdir().unwrap();
    let path = project.path().join("a.css");
    for (source, expected) in CASES {
        let expected = format!("a {{\n  {expected};\n}}\n");
        std::fs::write(&path, format!("a {{\n  {source};\n}}\n")).unwrap();
        for run in ["first", "second"] {
            let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
                .args(["fmt", "--no-cache", "a.css"])
                .current_dir(project.path())
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            assert_eq!(
                std::fs::read_to_string(&path).unwrap(),
                expected,
                "{run} run of {source}"
            );
        }
    }
}
