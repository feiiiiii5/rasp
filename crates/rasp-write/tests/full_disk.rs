#![cfg(unix)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const TARGET: &str = "RASP_WRITE_TARGET";
const SIZE: &str = "RASP_WRITE_SIZE";
const BLOCK: usize = 512;

#[test]
#[ignore = "the tests below start it with a limit"]
fn write_the_target() {
    let path = PathBuf::from(std::env::var_os(TARGET).unwrap());
    let size = std::env::var(SIZE).unwrap().parse().unwrap();
    std::process::exit(match rasp_write::replace(&path, new_text(size)) {
        Ok(()) => 0,
        Err(_) => 3,
    });
}

fn new_text(size: usize) -> String {
    "new\n".repeat(size.div_ceil(4))
}

fn replace_below(setup: &str, path: &Path, size: usize) -> bool {
    let code = Command::new("sh")
        .args(["-c", &format!("{setup} exec \"$0\" \"$@\"")])
        .arg(std::env::current_exe().unwrap())
        .args(["--ignored", "--exact", "write_the_target", "--nocapture"])
        .env(TARGET, path)
        .env(SIZE, size.to_string())
        .output()
        .unwrap()
        .status
        .code();
    assert!(matches!(code, Some(0 | 3)), "{code:?}");
    code == Some(0)
}

fn names(directory: &Path) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[test]
fn a_write_that_fails_at_any_block_leaves_the_old_text() {
    let old = "old text\n".repeat(200);
    let blocks = 12;
    let mut outcomes = Vec::new();
    for limit in 0..=blocks {
        for before in [Some(&old), None] {
            let directory = tempfile::tempdir().unwrap();
            let path = directory.path().join("a.txt");
            if let Some(before) = before {
                fs::write(&path, before).unwrap();
            }
            let setup = format!("trap '' XFSZ; ulimit -f {limit};");
            let replaced = replace_below(&setup, &path, blocks * BLOCK);
            let expected = if replaced {
                Some(new_text(blocks * BLOCK))
            } else {
                before.cloned()
            };
            assert!(
                fs::read_to_string(&path).ok() == expected,
                "replaced: {replaced}, with a limit of {limit} blocks"
            );
            let left: &[&str] = if expected.is_some() { &["a.txt"] } else { &[] };
            assert_eq!(names(directory.path()), left);
            outcomes.push(replaced);
        }
    }
    assert!(outcomes.contains(&true) && outcomes.contains(&false));
}

#[cfg(target_os = "linux")]
#[test]
fn a_kill_at_any_moment_leaves_the_old_or_the_new_text() {
    use std::time::Duration;

    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("a.txt");
    let old = "old text\n".repeat(100_000);
    let size = 4_000_000;
    let new = new_text(size);
    for delay in 0..40 {
        fs::write(&path, &old).unwrap();
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["--ignored", "--exact", "write_the_target"])
            .env(TARGET, &path)
            .env(SIZE, size.to_string())
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        std::thread::sleep(Duration::from_micros(delay * 250));
        child.kill().unwrap();
        child.wait().unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text == old || text == new, "{} bytes", text.len());
    }
}
