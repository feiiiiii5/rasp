#![cfg(feature = "js")]

use std::process::Command;

fn format(source: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.md"), source).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "a.md"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    std::fs::read_to_string(dir.path().join("a.md")).unwrap()
}

#[test]
fn selectors_without_a_block_are_kept_as_written() {
    for text in [
        "/* one */\n:host(.a)::slotted(b)\n\n/* two */\n:host(.a) ::slotted(b)",
        ".x::slotted(b)\n:host(.a) .c",
        "a:hover b:focus",
    ] {
        let source = format!("```css\n{text}\n```\n");
        assert_eq!(format(&source), source);
    }
}

#[test]
fn declarations_without_a_block_are_formatted() {
    let source = "```css
color:red;
--a:b:c;
filter:progid:DXImageTransform.Microsoft.gradient(enabled=false);
background:url(data:x);
```
";
    let want = "```css
color: red;
--a: b:c;
filter: progid:DXImageTransform.Microsoft.gradient(enabled=false);
background: url(data:x);
```
";
    assert_eq!(format(source), want);
}
