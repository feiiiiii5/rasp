#![cfg(all(feature = "markup", feature = "js"))]

use std::path::Path;
use std::process::Command;

fn rasp(dir: &Path, text: &str) -> String {
    let path = dir.join("a.svelte");
    std::fs::write(&path, text).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "."])
        .current_dir(dir)
        .env("NO_COLOR", "1")
        .env("RASP_NO_CACHE", "1")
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
fn a_long_pattern_keeps_no_part_of_the_helper_declaration() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".git")).unwrap();
    for length in 50..90 {
        let name = "a".repeat(length);
        for pattern in [
            name.clone(),
            format!("[b, {name}]"),
            format!("[{name}, b]"),
            format!("{{ b, {name} }}"),
            format!("[b, ...{name}]"),
        ] {
            let source = format!(
                "{{#each items as {pattern}, i (i)}}\n  <p>x</p>\n{{/each}}\n{{#await one then {pattern}}}\n  <p>x</p>\n{{/await}}\n"
            );
            let compact = |text: &str| {
                text.split_ascii_whitespace()
                    .collect::<String>()
                    .replace(",}", "}")
                    .replace(",]", "]")
            };
            let formatted = rasp(dir.path(), &source);
            assert_eq!(compact(&formatted), compact(&source), "{formatted}");
            assert_eq!(rasp(dir.path(), &formatted), formatted, "second run");
        }
    }
}
