#![cfg(unix)]

use std::path::Path;
use std::process::{Command, Stdio};

fn files(root: &Path, config: &Path, args: &[&str]) -> Vec<String> {
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .arg("files")
        .args(args)
        .current_dir(root)
        .env("NO_COLOR", "1")
        .env("XDG_CONFIG_HOME", config)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let mut found: Vec<String> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::to_owned)
        .collect();
    found.sort();
    found
}

#[test]
fn global_ignore_files_apply_unless_turned_off() {
    let config = tempfile::tempdir().unwrap();
    let repo = tempfile::tempdir().unwrap();
    for name in ["a.txt", "b.log", "c.tmp"] {
        std::fs::write(repo.path().join(name), "").unwrap();
    }
    std::fs::create_dir_all(config.path().join("rasp")).unwrap();
    std::fs::create_dir_all(config.path().join("fd")).unwrap();
    std::fs::write(config.path().join("rasp/ignore"), "*.log\n").unwrap();
    std::fs::write(config.path().join("fd/ignore"), "*.tmp\n").unwrap();
    assert_eq!(files(repo.path(), config.path(), &[]), ["a.txt"]);
    let all = ["a.txt", "b.log", "c.tmp"];
    assert_eq!(
        files(repo.path(), config.path(), &["--no-global-ignore-file"]),
        all
    );
    assert_eq!(files(repo.path(), config.path(), &["--no-ignore"]), all);
}
