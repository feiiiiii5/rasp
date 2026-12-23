use std::process::Command;

fn fmt(name: &str, text: &str) -> (Option<i32>, String, String) {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join(name);
    std::fs::write(&path, text).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "--no-cache"])
        .current_dir(root.path())
        .output()
        .unwrap();
    (
        output.status.code(),
        std::fs::read_to_string(&path).unwrap(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
    )
}

#[test]
fn a_cjs_file_with_module_syntax_is_formatted() {
    for name in ["a.cjs", "a.cts"] {
        for (text, expected) in [
            (
                "import a from 'b'\nconst c  = a\n",
                "import a from \"b\";\nconst c = a;\n",
            ),
            ("export const c  = 1\n", "export const c = 1;\n"),
        ] {
            let (code, after, shown) = fmt(name, text);
            assert_eq!(code, Some(0), "{name}: {shown}");
            assert_eq!(after, expected, "{name}");
        }
    }
}

#[test]
fn a_script_stays_a_script() {
    let (code, after, shown) = fmt("a.cjs", "with (a) { b  }\nreturn  a\n");
    assert_eq!(code, Some(0), "{shown}");
    assert_eq!(after, "with (a) {\n  b;\n}\nreturn a;\n");
}

#[test]
fn a_broken_cjs_file_keeps_its_first_error() {
    let text = "import a from 'b'\nconst c  =\n";
    let (code, after, shown) = fmt("a.cjs", text);
    assert_eq!(code, Some(2), "{shown}");
    assert_eq!(after, text);
    assert!(shown.contains("1:1"), "{shown}");
}
