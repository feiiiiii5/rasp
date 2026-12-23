use std::process::Command;

fn formatted(text: &str) -> String {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("a.md");
    std::fs::write(&path, text).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "--no-cache"])
        .current_dir(root.path())
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    std::fs::read_to_string(&path).unwrap()
}

#[test]
fn code_blocks_with_less_common_names_are_formatted() {
    for (names, code, expected) in [
        ("node es6 es jsm wxs", "a  = 1", "a = 1;"),
        ("mts cts", "a  = 1", "a = 1;"),
        ("typescriptreact", "<b >a</b>", "<b>a</b>"),
        (
            "webmanifest har tfstate code-workspace",
            "{\"a\":1}",
            "{ \"a\": 1 }",
        ),
        (
            "geojson topojson importmap",
            "{\"a\":1}",
            "{\n  \"a\": 1\n}",
        ),
        ("graphqls", "query  { a }", "query {\n  a\n}"),
        ("htm xht", "<p >a</p>", "<p>a</p>"),
        ("mkd mdown", "* a", "- a"),
        (
            "pcss wxss less-css",
            "a{b:c;d:e}",
            "a {\n  b: c;\n  d: e;\n}",
        ),
        ("sublime-syntax", "a:   1", "a: 1"),
    ] {
        for name in names.split(' ') {
            assert_eq!(
                formatted(&format!("```{name}\n{code}\n```\n")),
                format!("```{name}\n{expected}\n```\n")
            );
        }
    }
}

#[test]
fn code_blocks_with_other_names_stay() {
    for name in ["nodejs", "Node", "text", "toml", "jsonp", "sh"] {
        let text = format!("```{name}\na  = 1\n```\n");
        assert_eq!(formatted(&text), text);
    }
}
