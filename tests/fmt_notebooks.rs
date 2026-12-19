#![cfg(all(unix, feature = "python"))]

use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const NOTEBOOK: &str = r#"{
 "nbformat_minor": 5,
 "nbformat": 4,
 "metadata": {},
 "cells": [
  {
   "source": ["x  =  1"],
   "outputs": [],
   "metadata": {},
   "execution_count": null,
   "cell_type": "code"
  }
 ]
}
"#;

fn write(root: &Path, name: &str, text: &str) {
    let path = root.join(name);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap_or_else(|error| panic!("{error}"));
    }
    std::fs::write(path, text).unwrap_or_else(|error| panic!("{error}"));
}

fn finishes(root: &Path, args: &[&str]) -> bool {
    let mut child = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(args)
        .current_dir(root)
        .env("NO_COLOR", "1")
        .env("RASP_NO_CACHE", "1")
        .env_remove("GITHUB_ACTIONS")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap_or_else(|error| panic!("{error}"));
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(60) {
        if child
            .try_wait()
            .unwrap_or_else(|error| panic!("{error}"))
            .is_some()
        {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    drop(child.kill());
    drop(child.wait());
    false
}

#[test]
fn formatting_never_reads_notebooks_in_ignored_directories() {
    let dir = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let root = dir.path();
    std::fs::create_dir_all(root.join(".git")).unwrap_or_else(|error| panic!("{error}"));
    write(root, ".gitignore", "ignored/\n");
    write(root, "a.py", "y  =  2\n");
    write(root, "nb.ipynb", NOTEBOOK);
    std::fs::create_dir_all(root.join("ignored")).unwrap_or_else(|error| panic!("{error}"));
    let made = Command::new("mkfifo")
        .arg(root.join("ignored/trap.ipynb"))
        .status()
        .unwrap_or_else(|error| panic!("{error}"));
    assert!(made.success());

    assert!(
        finishes(root, &["fmt"]),
        "rasp fmt blocked reading a notebook in an ignored directory"
    );

    let notebook =
        std::fs::read_to_string(root.join("nb.ipynb")).unwrap_or_else(|error| panic!("{error}"));
    assert!(notebook.contains("\"x = 1\""), "{notebook}");
    let first = |key: &str| {
        notebook
            .find(key)
            .unwrap_or_else(|| panic!("{key} missing: {notebook}"))
    };
    assert!(first("\"cell_type\"") < first("\"source\""), "{notebook}");
    assert!(first("\"cells\"") < first("\"nbformat\""), "{notebook}");
    let python =
        std::fs::read_to_string(root.join("a.py")).unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(python, "y = 2\n");
}

#[test]
fn lint_fix_never_reads_notebooks_in_ignored_directories() {
    let dir = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let root = dir.path();
    std::fs::create_dir_all(root.join(".git")).unwrap_or_else(|error| panic!("{error}"));
    write(root, ".gitignore", "ignored/\n");
    write(root, "a.py", "import os\n");
    std::fs::create_dir_all(root.join("ignored")).unwrap_or_else(|error| panic!("{error}"));
    let made = Command::new("mkfifo")
        .arg(root.join("ignored/trap.ipynb"))
        .status()
        .unwrap_or_else(|error| panic!("{error}"));
    assert!(made.success());

    assert!(
        finishes(root, &["lint", "--fix"]),
        "rasp lint --fix blocked reading a notebook in an ignored directory"
    );
}
