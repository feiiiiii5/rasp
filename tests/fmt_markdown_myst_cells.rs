#![cfg(feature = "js")]

use std::path::PathBuf;
use std::process::Command;

fn format(page: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("a.md");
    std::fs::write(&file, page).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "a.md"])
        .current_dir(dir.path())
        .env("RASP_NO_CACHE", "1")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    std::fs::read_to_string(file).unwrap()
}

fn prettier(page: &str) -> Option<String> {
    let binary = PathBuf::from(std::env::var_os("RASP_PARITY_PRETTIER")?);
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("a.md");
    std::fs::write(&file, page).unwrap();
    let out = Command::new(binary).arg(&file).output().unwrap();
    Some(String::from_utf8(out.stdout).unwrap())
}

#[test]
fn a_cell_marker_after_front_matter_stays_a_marker() {
    for page in [
        "---\nkernel: python\n---\n\n+++ {\"id\": \"a\"}\n\nText\n\n+++\n\nMore\n",
        "---\nkernel: python\n---\n\n+++\n\nText\n\n+++ {\"id\": \"b\"}\n",
    ] {
        assert_eq!(format(page), page);
        if let Some(expected) = prettier(page) {
            assert_eq!(page, expected);
        }
    }
}

#[test]
fn a_marker_that_would_become_front_matter_is_still_escaped() {
    let formatted = "\\+++\n\nText\n\n+++\n";
    assert_eq!(format("\n+++\n\nText\n\n+++\n"), formatted);
    assert_eq!(format(formatted), formatted);
}
