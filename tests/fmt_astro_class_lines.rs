#![cfg(feature = "js")]

use std::io::Write as _;
use std::process::{Command, Stdio};

fn rasp(mode: &str, text: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".git")).unwrap();
    std::fs::write(
        dir.path().join(".prettierrc"),
        format!("{{ \"astroCompressHTML\": \"{mode}\" }}"),
    )
    .unwrap();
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
fn a_class_list_keeps_its_lines() {
    let source = "<div\n  class=\"a  b\n    c  d\n   e \">x</div>\n<p class=\" f   g \">h</p>\n";
    for mode in ["jsx", "html", "none"] {
        let expected =
            "<div\n  class=\"a b\n    c d\n   e\"\n>\n  x\n</div>\n<p class=\"f g\">h</p>\n";
        let first = rasp(mode, source);
        assert_eq!(first, expected, "{mode}");
        assert_eq!(rasp(mode, &first), first, "second run, {mode}");
    }
}
