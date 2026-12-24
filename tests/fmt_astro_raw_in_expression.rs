#![cfg(all(feature = "markup", feature = "js"))]

use std::path::Path;
use std::process::Command;

const NAME: &str = "page.astro";

const CASES: &[(&str, &str, &str)] = &[
    (
        "{}",
        "{a.length > 0 && a.length < 100 && a.isReadyForPublication && <textarea name=\"a\"></textarea>}\n",
        "{a.length > 0 &&\n  a.length < 100 &&\n  a.isReadyForPublication && <textarea name=\"a\"></textarea>}\n",
    ),
    (
        "{}",
        "{a.length > 0 && a.length < 100 && a.isReadyForPublication && <pre data-title=\"a\"><code>{b}</code></pre>}\n",
        "{a.length > 0 &&\n  a.length < 100 &&\n  a.isReadyForPublication && <pre data-title=\"a\"><code>{b}</code></pre>}\n",
    ),
    (
        "{}",
        "{a.length > 0 && a.length < 100 && a.isReadyForPublication && <script type=\"application/ld+json\" set:html={b} />}\n",
        "{a.length > 0 && a.length < 100 && a.isReadyForPublication && (\n  <script type=\"application/ld+json\" set:html={b} />\n)}\n",
    ),
    (
        "{}",
        "{a.length > 0 && a.length < 100 && a.isReadyForPublication && <p>{b}</p>}\n",
        "{a.length > 0 && a.length < 100 && a.isReadyForPublication && <p>{b}</p>}\n",
    ),
    (
        "{}",
        "{a.map((b) => {\n  return <pre data-title=\"a long title of a block\"><code>{b} and even more text</code></pre>;\n})}\n",
        "{a.map((b) => {\n  return <pre data-title=\"a long title of a block\"><code>{b} and even more text</code></pre>;\n})}\n",
    ),
    (
        "{\"astroCompressHTML\":\"none\"}",
        "{a.map((b) => <Card {...b} />)}\n",
        "{a.map((b) => (\n  <Card {...b} />\n))}\n",
    ),
    (
        "{\"astroCompressHTML\":\"none\"}",
        "{a.map((b) => <><b>text</b></>)}\n",
        "{a.map((b) => (\n  <><b>text</b></>\n))}\n",
    ),
    (
        "{\"astroCompressHTML\":\"none\"}",
        "{a && <Card one=\"a long value of an attribute\" two=\"another long value of one\" />}\n",
        "{a && (\n  <Card one=\"a long value of an attribute\" two=\"another long value of one\" />\n)}\n",
    ),
    (
        "{\"astroCompressHTML\":\"none\"}",
        "{a && <p class=\"a long value of an attribute\">some text and even more text in here</p>}\n",
        "{a && <p class=\"a long value of an attribute\">\n  some text and even more text in here\n</p>}\n",
    ),
    (
        "{\"astroCompressHTML\":\"html\"}",
        "{a.map((b) => <Card {...b} />)}\n",
        "{a.map((b) => (\n  <Card {...b} />\n))}\n",
    ),
    (
        "{\"astroCompressHTML\":\"html\"}",
        "{a.map((b) => <><b>text</b></>)}\n",
        "{a.map((b) => (\n  <><b>text</b></>\n))}\n",
    ),
    (
        "{\"astroCompressHTML\":\"html\"}",
        "{a && <Card one=\"a long value of an attribute\" two=\"another long value of one\" />}\n",
        "{a && (\n  <Card one=\"a long value of an attribute\" two=\"another long value of one\" />\n)}\n",
    ),
    (
        "{\"astroCompressHTML\":\"html\"}",
        "{a && <p class=\"a long value of an attribute\">some text and even more text in here</p>}\n",
        "{a && <p class=\"a long value of an attribute\">\n  some text and even more text in here\n</p>}\n",
    ),
];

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
fn markup_in_an_expression_has_the_parentheses_prettier_gives_it() {
    for (config, source, expected) in CASES {
        assert_formats(config, source, expected);
    }
}
