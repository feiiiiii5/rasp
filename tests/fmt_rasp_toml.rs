use std::path::Path;
use std::process::{Command, Output, Stdio};

fn rasp(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(args)
        .current_dir(dir)
        .env("NO_COLOR", "1")
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

fn repo(files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".git")).unwrap();
    for (rel, text) in files {
        std::fs::write(dir.path().join(rel), text).unwrap();
    }
    dir
}

fn read(dir: &Path, rel: &str) -> String {
    std::fs::read_to_string(dir.join(rel)).unwrap()
}

const SHARED: &str = "[fmt]
use_tabs = true
single_quote = true
quote_props = \"consistent\"
arrow_parens = \"avoid\"
end_of_line = \"crlf\"
[fmt.json]
use_tabs = false
tab_width = 4
[fmt.yaml]
single_quote = true
[fmt.markdown]
prose_wrap = \"always\"
print_width = 40
";

#[test]
fn rasp_toml_options_and_per_language_tables_shape_the_output() {
    let dir = repo(&[
        ("rasp.toml", SHARED),
        (
            "a.js",
            "const o = {\"a\": 1, b: \"x\"};\nconst f = (x) => x;\nfunction g() {\n  return o;\n}\n",
        ),
        ("d.json", "{\n\"a\":{\n\"b\":1}}\n"),
        ("c.yaml", "k:\n  - a\n  - \"b\"\n"),
        (
            "r.md",
            "# T\n\nThis is a long paragraph of prose that goes on and on past the print width setting for sure.\n",
        ),
    ]);
    let d = dir.path();
    let out = rasp(d, &["fmt", "a.js", "d.json", "c.yaml", "r.md"]);
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert_eq!(
        read(d, "a.js"),
        "const o = { a: 1, b: 'x' };\r\nconst f = x => x;\r\nfunction g() {\r\n\treturn o;\r\n}\r\n"
    );
    assert_eq!(
        read(d, "d.json"),
        "{\r\n    \"a\": {\r\n        \"b\": 1\r\n    }\r\n}\r\n"
    );
    assert_eq!(read(d, "c.yaml"), "k:\r\n  - a\r\n  - 'b'\r\n");
    assert_eq!(
        read(d, "r.md"),
        "# T\r\n\r\nThis is a long paragraph of prose that\r\ngoes on and on past the print width\r\nsetting for sure.\r\n"
    );
    let check = rasp(d, &["fmt", "--check", "a.js", "d.json", "c.yaml", "r.md"]);
    assert_eq!(check.status.code(), Some(0), "{check:?}");
}

#[test]
fn an_invalid_fmt_option_type_fails_with_the_table_named() {
    let dir = repo(&[
        ("rasp.toml", "[fmt]\nuse_tabs = \"yes\"\n"),
        ("x.js", "1\n"),
    ]);
    let out = rasp(dir.path(), &["fmt", "x.js"]);
    assert_eq!(out.status.code(), Some(2), "{out:?}");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("invalid type: string \"yes\", expected a boolean in [fmt]"),
        "{stderr}"
    );
    assert_eq!(read(dir.path(), "x.js"), "1\n");
}
