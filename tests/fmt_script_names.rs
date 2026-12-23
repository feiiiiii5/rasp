#![cfg(feature = "js")]

use std::process::Command;

fn formatted(name: &str, source: &str) -> String {
    let project = tempfile::tempdir().unwrap();
    let path = project.path().join(name);
    std::fs::write(&path, source).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "--no-cache", "."])
        .current_dir(project.path())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    std::fs::read_to_string(&path).unwrap()
}

#[test]
fn a_fence_with_another_name_of_a_language_is_formatted() {
    for (names, source, expected) in [
        (
            &["es", "es6", "jsm", "node", "typescriptreact"][..],
            "a = {b  : 1}",
            "a = { b: 1 };",
        ),
        (
            &["geojson", "importmap", "topojson"],
            "{\"a\":[1]}",
            "{\n  \"a\": [\n    1\n  ]\n}",
        ),
        (&["webmanifest"], "{\"a\":[1]}", "{ \"a\": [1] }"),
        (&["htm"], "<a   b=\"c\"></a>", "<a b=\"c\"></a>"),
    ] {
        for name in names {
            assert_eq!(
                formatted("a.md", &format!("```{name}\n{source}\n```\n")),
                format!("```{name}\n{expected}\n```\n")
            );
        }
    }
}

#[test]
fn a_script_with_another_extension_is_formatted() {
    for name in ["a.es", "a.es6", "a.jsm", "a.wxs"] {
        assert_eq!(formatted(name, "a = {b  : 1}\n"), "a = { b: 1 };\n");
    }
    assert_eq!(
        formatted("a.importmap", "{\"a\":{},\n\"b\":[1]}\n"),
        "{\n  \"a\": {},\n  \"b\": [\n    1\n  ]\n}\n"
    );
}
