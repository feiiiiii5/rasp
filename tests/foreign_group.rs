#![cfg(unix)]

use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _, chown};
use std::os::unix::process::CommandExt as _;
use std::path::Path;
use std::process::Command;

const USER: u32 = 65534;

fn give_to_user(path: &Path, mode: u32) -> bool {
    std::fs::write(path, "{\"a\":1}\n").unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
    chown(path.parent().unwrap(), Some(USER), Some(USER)).is_ok()
        && chown(path, Some(USER), Some(0)).is_ok()
}

fn format_as_user(path: &Path) -> (String, u32, u32) {
    let dir = path.parent().unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "--no-cache", "a.json"])
        .current_dir(dir)
        .env("HOME", dir)
        .uid(USER)
        .gid(USER)
        .output()
        .unwrap();
    let metadata = std::fs::metadata(path).unwrap();
    let text = std::fs::read_to_string(path).unwrap();
    let errors = String::from_utf8_lossy(&output.stderr) + String::from_utf8_lossy(&output.stdout);
    (
        format!("{text}{errors}"),
        metadata.uid(),
        metadata.mode() & 0o7777,
    )
}

#[test]
fn a_file_of_a_group_the_user_is_not_in_is_formatted() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.json");
    if !give_to_user(&path, 0o644) {
        return;
    }
    let (text, user, mode) = format_as_user(&path);
    assert!(text.starts_with("{ \"a\": 1 }\n"), "{text}");
    assert_eq!((user, mode), (USER, 0o644));
}

#[test]
fn a_file_only_its_group_can_read_is_left_alone() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.json");
    if !give_to_user(&path, 0o640) {
        return;
    }
    let (text, user, mode) = format_as_user(&path);
    assert!(text.starts_with("{\"a\":1}\n"), "{text}");
    assert!(text.contains("cannot be replaced in one step"), "{text}");
    assert_eq!((user, mode), (USER, 0o640));
    assert_eq!(std::fs::metadata(&path).unwrap().gid(), 0);
}
