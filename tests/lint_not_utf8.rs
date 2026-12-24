use std::process::Command;

const SCRIPT: &[u8] = b"#!/bin/sh\n# \xe9\nfoo=`date`\necho \"$foo\"\n";

#[test]
fn fix_leaves_files_that_are_not_utf8_and_fixes_the_others() {
    let project = tempfile::tempdir().unwrap();
    for (name, text) in [
        ("latin.sql", &b"-- \xe9\nselect 1\n"[..]),
        ("latin.sh", SCRIPT),
        ("plain.sql", b"SELECT a from b\n"),
        ("plain.sh", b"#!/bin/sh\nfoo=`date`\necho \"$foo\"\n"),
    ] {
        std::fs::write(project.path().join(name), text).unwrap();
    }
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["lint", "--fix"])
        .current_dir(project.path())
        .env_remove("GITHUB_ACTIONS")
        .output()
        .unwrap();
    let read = |name: &str| std::fs::read(project.path().join(name)).unwrap();
    let shown = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(read("latin.sh"), SCRIPT, "{shown}");
    assert_eq!(read("latin.sql"), b"-- \xe9\nselect 1\n", "{shown}");
    assert_eq!(
        read("plain.sh"),
        b"#!/bin/sh\nfoo=$(date)\necho \"$foo\"\n",
        "{shown}"
    );
    assert_ne!(read("plain.sql"), b"SELECT a from b\n", "{shown}");
}
