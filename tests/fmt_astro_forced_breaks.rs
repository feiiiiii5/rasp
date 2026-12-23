#![cfg(all(feature = "markup", feature = "js"))]

use std::path::Path;
use std::process::Command;

const NAME: &str = "page.astro";

const SOURCE: &str = "<p><a {href}>{name}</a></p>\n<p><a href=\"x\"><b>{name}</b></a></p>\n<p><a>{n}<!-- c --></a></p>\n<div><p>{a && <b>x</b>}</p></div>\n<div><p><>x</></p></div>\n<li>{a}<b>{c}</b></li>\n<div><p><b>x</b></p></div>\n";

const EXPECTED: &str = "<p><a {href}>{name}</a></p>\n<p>\n  <a href=\"x\"><b>{name}</b></a>\n</p>\n<p><a>{n}<!-- c --></a></p>\n<div><p>{a && <b>x</b>}</p></div>\n<div><p><>x</></p></div>\n<li>{a}<b>{c}</b></li>\n<div>\n  <p><b>x</b></p>\n</div>\n";

fn rasp(root: &Path) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "--no-cache", NAME])
        .current_dir(root)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    std::fs::read_to_string(root.join(NAME)).unwrap()
}

fn assert_formats(config: &str, source: &str, expected: &str) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir_all(root.join(".git")).unwrap();
    std::fs::write(root.join(".prettierrc"), config).unwrap();
    std::fs::write(root.join(NAME), source).unwrap();
    assert_eq!(rasp(root), expected, "{source}");
    assert_eq!(rasp(root), expected, "second run of {source}");
}

#[test]
fn an_expression_inside_an_element_does_not_break_its_parent() {
    for mode in ["none", "html"] {
        let config = format!("{{\"astroCompressHTML\": \"{mode}\"}}");
        assert_formats(&config, SOURCE, EXPECTED);
    }
}
