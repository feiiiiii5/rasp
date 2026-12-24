#![cfg(feature = "js")]

use std::io::Write as _;
use std::process::{Command, Stdio};

fn rasp(mode: &str, text: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".git")).unwrap();
    std::fs::write(
        dir.path().join(".prettierrc"),
        format!("{{ \"astroCompressHTML\": \"{mode}\", \"bracketSameLine\": true }}"),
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

const SOURCE: &str = "\
<Foo size=\"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\" variant=\"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb\" />
<img size=\"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\" variant=\"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb\">
<Foo size=\"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb\" />
<Foo size={aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa(\"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb\", ccccccc)} />
<div size=\"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\" variant=\"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb\">
  c
</div>
";

const EXPECTED: &str = "\
<Foo
  size=\"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\"
  variant=\"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb\"
/>
<img
  size=\"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\"
  variant=\"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb\"
/>
<Foo
  size=\"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb\" />
<Foo
  size={aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa(
    \"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb\",
    ccccccc,
  )}
/>
<div
  size=\"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\"
  variant=\"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb\">
  c
</div>
";

#[test]
fn a_self_closing_tag_that_breaks_ends_on_its_own_line() {
    for mode in ["html", "none"] {
        let first = rasp(mode, SOURCE);
        assert_eq!(first, EXPECTED, "{mode}");
        assert_eq!(rasp(mode, &first), first, "second run, {mode}");
    }
}
