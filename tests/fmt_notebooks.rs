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

const WIDE: &str = r#"{
 "cells": [
  {
   "cell_type": "code",
   "execution_count": 1,
   "metadata": {"seed/first": -9223372036854775809},
   "outputs": [
    {
     "data": {
      "application/json": {"id": 123456789012345678901234567890, "rate": 0.5, "text": "18446744073709551616"},
      "text/plain": ["18446744073709551616"]
     },
     "execution_count": 1,
     "metadata": {},
     "output_type": "execute_result"
    }
   ],
   "source": ["import os\n", "x  =  123456789012345678901234567890"]
  }
 ],
 "metadata": {},
 "nbformat": 4,
 "nbformat_minor": 4
}
"#;

fn assert_every_digit(text: &str) {
    for kept in [
        "\"seed/first\": -9223372036854775809\n",
        "\"id\": 123456789012345678901234567890,\n",
        "\"rate\": 0.5,\n",
        "\"text\": \"18446744073709551616\"\n",
    ] {
        assert!(text.contains(kept), "{kept} missing in {text}");
    }
}

#[test]
fn integers_of_a_notebook_keep_every_digit() {
    for args in [&["fmt", "nb.ipynb"][..], &["lint", "--fix", "nb.ipynb"]] {
        let dir = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
        write(dir.path(), "nb.ipynb", WIDE);
        assert!(finishes(dir.path(), args), "{args:?}");
        let text = std::fs::read_to_string(dir.path().join("nb.ipynb"))
            .unwrap_or_else(|error| panic!("{error}"));
        assert_ne!(text, WIDE);
        assert_every_digit(&text);
    }
}

#[test]
fn integers_of_a_notebook_on_stdin_keep_every_digit() {
    let dir = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let mut child = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "--stdin-filename", "nb.ipynb"])
        .current_dir(dir.path())
        .env("RASP_NO_CACHE", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap_or_else(|error| panic!("{error}"));
    let mut stdin = child.stdin.take().unwrap_or_else(|| panic!("no stdin"));
    std::io::Write::write_all(&mut stdin, WIDE.as_bytes())
        .unwrap_or_else(|error| panic!("{error}"));
    drop(stdin);
    let output = child
        .wait_with_output()
        .unwrap_or_else(|error| panic!("{error}"));
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(
        text.contains("x = 123456789012345678901234567890"),
        "{text}"
    );
    assert_every_digit(&text);
}

#[test]
fn a_notebook_with_many_wide_integers_formats_in_time() {
    let dir = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let wide: Vec<String> = (0..80_000)
        .map(|index| format!("1234567890123456789012345{index:05}"))
        .collect();
    let numbers = wide.join(",");
    let notebook = format!(
        r#"{{"cells": [{{"cell_type": "code", "execution_count": null, "id": "a", "metadata": {{"wide": [{numbers}]}}, "outputs": [], "source": ["x  =  1"]}}], "metadata": {{}}, "nbformat": 4, "nbformat_minor": 5}}"#
    );
    write(dir.path(), "nb.ipynb", &notebook);
    assert!(finishes(dir.path(), &["fmt", "nb.ipynb"]));
    let text = std::fs::read_to_string(dir.path().join("nb.ipynb"))
        .unwrap_or_else(|error| panic!("{error}"));
    assert!(text.contains("\"x = 1\""));
    let kept: Vec<&str> = text
        .lines()
        .map(|line| line.trim().trim_end_matches(','))
        .filter(|line| line.starts_with("12345678901234567890"))
        .collect();
    assert_eq!(kept, wide);
}
