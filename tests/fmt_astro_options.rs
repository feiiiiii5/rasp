#![cfg(feature = "js")]

use std::io::Write as _;
use std::process::{Command, Stdio};

fn rasp(options: &str, text: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".git")).unwrap();
    std::fs::write(dir.path().join(".prettierrc"), options).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "--stdin-filepath", "input.astro"])
        .current_dir(dir.path())
        .env("NO_COLOR", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(text.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn the_options_of_the_astro_plugin_apply() {
    let source = "---\nconst  a=1\n---\n\n<A a={a} b={c} {d} />\n";
    for (options, expected) in [
        (
            "{ \"astroAllowShorthand\": true }",
            "---\nconst a = 1;\n---\n\n<A {a} b={c} {d} />\n",
        ),
        (
            "{ \"astroAllowShorthand\": false }",
            "---\nconst a = 1;\n---\n\n<A a={a} b={c} d={d} />\n",
        ),
        (
            "{ \"astroSkipFrontmatter\": true }",
            "---\nconst  a=1\n---\n\n<A a={a} b={c} {d} />\n",
        ),
        ("{}", "---\nconst a = 1;\n---\n\n<A a={a} b={c} {d} />\n"),
    ] {
        assert_eq!(rasp(options, source), expected, "{options}");
    }
}
