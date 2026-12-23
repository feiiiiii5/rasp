#![cfg(feature = "js")]

use std::process::Command;

fn formatted(ignore: &str, files: &[&str]) -> Vec<String> {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    std::fs::create_dir_all(root.join(".git")).unwrap();
    std::fs::write(root.join(".prettierignore"), ignore).unwrap();
    for file in files {
        let path = root.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "a = 'x'\n").unwrap();
    }
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "."])
        .current_dir(&root)
        .env_remove("GITHUB_ACTIONS")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    files
        .iter()
        .filter(|file| std::fs::read_to_string(root.join(file)).unwrap() != "a = 'x'\n")
        .map(ToString::to_string)
        .collect()
}

#[test]
fn a_file_in_an_ignored_folder_cannot_be_included_again() {
    let files = ["x.js", "a/x.js", "a/b/x.js"];
    assert_eq!(formatted("*\n!**/*.js\n", &files), ["x.js"]);
    assert_eq!(formatted("a/\n!a/x.js\n", &files), ["x.js"]);
    assert_eq!(formatted("a/**\n!a/b/x.js\n", &files), ["x.js"]);
    assert_eq!(formatted("a/*\n!a/x.js\n", &files), ["x.js", "a/x.js"]);
    assert_eq!(
        formatted("*\n!*/\n!**/*.js\n", &files),
        ["x.js", "a/x.js", "a/b/x.js"]
    );
}

#[test]
fn ignore_patterns_match_in_any_letter_case() {
    let files = ["x.js", "readme.js", "docs/x.js"];
    assert_eq!(formatted("README.js\nDocs/\n", &files), ["x.js"]);
}
