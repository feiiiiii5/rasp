#![cfg(all(feature = "markup", feature = "js"))]

use std::path::Path;
use std::process::Command;

const NAME: &str = "page.astro";

const CASES: &[(&str, &str, &str)] = &[
    (
        "{}",
        "<textarea style=\"height: 6rem;\" onclick=\"a( 1 )\" class=\"a   b\"></textarea>\n<textarea style='font-family: \"a\"' title=\"it's\"></textarea>\n<pre style=\"color:red;\" title='\"a\"'>a</pre>\n<div style=\"color:red;\" onclick=\"a( 1 )\"></div>\n<img srcset=\"/a.png 1x,/b.png 2x\" alt=\"\" />\n<Card style=\"a:b;\" title='\"a\"' is:raw>a</Card>\n",
        "<textarea style=\"height: 6rem;\" onclick=\"a( 1 )\" class=\"a b\"></textarea>\n<textarea style='font-family: \"a\"' title=\"it's\"></textarea>\n<pre style=\"color:red;\" title='\"a\"'>a</pre>\n<div style=\"color:red;\" onclick=\"a( 1 )\"></div>\n<img srcset=\"/a.png 1x,/b.png 2x\" alt=\"\" />\n<Card style=\"a:b;\" title='\"a\"' is:raw>a</Card>\n",
    ),
    (
        "{\"jsxSingleQuote\":true}",
        "<textarea style=\"height: 6rem;\" onclick=\"a( 1 )\" class=\"a   b\"></textarea>\n<textarea style='font-family: \"a\"' title=\"it's\"></textarea>\n<pre style=\"color:red;\" title='\"a\"'>a</pre>\n<div style=\"color:red;\" onclick=\"a( 1 )\"></div>\n<img srcset=\"/a.png 1x,/b.png 2x\" alt=\"\" />\n<Card style=\"a:b;\" title='\"a\"' is:raw>a</Card>\n",
        "<textarea style='height: 6rem;' onclick='a( 1 )' class='a b'></textarea>\n<textarea style='font-family: \"a\"' title=\"it's\"></textarea>\n<pre style='color:red;' title='\"a\"'>a</pre>\n<div style='color:red;' onclick='a( 1 )'></div>\n<img srcset='/a.png 1x,/b.png 2x' alt='' />\n<Card style='a:b;' title='\"a\"' is:raw>a</Card>\n",
    ),
    (
        "{\"astroCompressHTML\":\"html\"}",
        "<textarea style=\"height: 6rem;\" onclick=\"a( 1 )\" class=\"a   b\"></textarea>\n<textarea style='font-family: \"a\"' title=\"it's\"></textarea>\n<pre style=\"color:red;\" title='\"a\"'>a</pre>\n<div style=\"color:red;\" onclick=\"a( 1 )\"></div>\n<img srcset=\"/a.png 1x,/b.png 2x\" alt=\"\" />\n<Card style=\"a:b;\" title='\"a\"' is:raw>a</Card>\n",
        "<textarea style=\"height: 6rem\" onclick=\"a( 1 )\" class=\"a b\"></textarea>\n<textarea style=\"font-family: &quot;a&quot;\" title=\"it's\"></textarea>\n<pre style=\"color: red\" title='\"a\"'>a</pre>\n<div style=\"color: red\" onclick=\"a( 1 )\"></div>\n<img srcset=\"/a.png 1x, /b.png 2x\" alt=\"\" />\n<Card style=\"a:b;\" title='\"a\"' is:raw>a</Card>\n",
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
fn attributes_print_as_prettier_plugin_astro_prints_them() {
    for (config, source, expected) in CASES {
        assert_formats(config, source, expected);
    }
}
