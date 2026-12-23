#![cfg(unix)]

use std::collections::HashSet;
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::process::Command;

const SPACES: &str = "text  \n";
const WORKSPACE: (&str, &str) = (
    "package.json",
    "{\n  \"name\": \"top\",\n  \"workspaces\": [\"packages/*\"]\n}\n",
);

fn git(root: &Path, args: &[&str]) {
    let status = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .args(args)
        .current_dir(root)
        .status()
        .unwrap();
    assert!(status.success(), "git {args:?}");
}

fn rasp(root: &Path, args: &[&str]) -> (String, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(args)
        .current_dir(root)
        .env("RASP_NO_CACHE", "1")
        .output()
        .unwrap();
    (
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

fn write(root: &Path, files: &[(&str, &str)]) {
    for (name, text) in files {
        let path = root.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
}

fn repository(files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q"]);
    write(dir.path(), files);
    git(dir.path(), &["add", "."]);
    git(dir.path(), &["commit", "-qm", "first", "--allow-empty"]);
    dir
}

fn said_with_mode(root: &Path, folder: &str, mode: u32, args: &[&str]) -> Option<String> {
    let folder = root.join(folder);
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(mode)).unwrap();
    let reads_everything = folder.join("inside").metadata().is_ok();
    let (_, said) = rasp(root, args);
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755)).unwrap();
    (!reads_everything).then_some(said)
}

fn skipped(said: &str) -> Vec<&str> {
    said.lines()
        .filter(|line| line.contains("skipped") || line.contains("open"))
        .collect()
}

#[test]
fn a_selected_file_that_cannot_be_read_is_named_once() {
    let dir = repository(&[
        WORKSPACE,
        ("locked/a.py", "x = 1\n"),
        ("locked/deep/b.js", "let a;\n"),
        ("locked/inside", ""),
    ]);
    let root = dir.path();
    write(root, &[("locked/a.py", "x = 1  \n"), ("b.txt", SPACES)]);
    std::os::unix::fs::symlink("round", root.join("round")).unwrap();
    git(root, &["add", "."]);
    for mode in [0o000, 0o444] {
        for args in [
            vec!["check", "--staged"],
            vec!["spell", "--staged"],
            vec!["fmt", "--check", "--staged"],
            vec!["lint", "--staged"],
            vec!["check", "--changed", "HEAD"],
            vec!["check", "--affected", "HEAD"],
        ] {
            let Some(said) = said_with_mode(root, "locked", mode, &args) else {
                return;
            };
            assert!(
                said.contains("skipped locked") && said.contains("Permission denied"),
                "{args:?} with {mode:o}: {said}"
            );
            let named = skipped(&said);
            let once: HashSet<&&str> = named.iter().collect();
            assert_eq!(named.len(), once.len(), "{args:?} with {mode:o}: {said}");
            assert!(mode != 0 || named.len() == 1, "{args:?}: {said}");
        }
        let aside = ["check", "--staged", "b.txt"];
        let said = said_with_mode(root, "locked", mode, &aside).unwrap();
        assert_eq!(skipped(&said).len(), 0, "{aside:?} with {mode:o}: {said}");
    }
}

#[test]
fn a_new_folder_that_cannot_be_read_is_named_unless_it_is_ignored() {
    let dir = repository(&[WORKSPACE, ("a.txt", "text\n")]);
    let root = dir.path();
    write(root, &[("shut/b.txt", SPACES), ("shut/inside", "")]);
    for scope in ["--changed", "--affected"] {
        let args = ["check", scope, "HEAD"];
        let Some(said) = said_with_mode(root, "shut", 0o000, &args) else {
            return;
        };
        assert!(said.contains("skipped shut: "), "{args:?}: {said}");
        assert_eq!(skipped(&said).len(), 1, "{args:?}: {said}");
    }
    write(root, &[(".raspignore", "shut\n")]);
    let args = ["check", "--changed", "HEAD"];
    let said = said_with_mode(root, "shut", 0o000, &args).unwrap();
    assert_eq!(skipped(&said).len(), 0, "{said}");
}

#[test]
fn a_new_folder_with_a_control_character_is_named_and_one_outside_the_project_is_not() {
    let dir = repository(&[("app/rasp.toml", ""), ("app/a.py", "x = 1\n")]);
    let app = dir.path().join("app");
    write(&app, &[("bell\u{7}/inside", "")]);
    let changed = ["check", "--changed", "HEAD"];
    let Some(said) = said_with_mode(&app, "bell\u{7}", 0o000, &changed) else {
        return;
    };
    assert_eq!(skipped(&said).len(), 1, "{said}");
    write(
        dir.path(),
        &[("other/b.py", "x = 1\n"), ("other/inside", "")],
    );
    git(dir.path(), &["add", "."]);
    for command in [
        ["check", "--staged"].as_slice(),
        &["spell", "--staged"],
        &["fmt", "--check", "--staged"],
        &["lint", "--staged"],
    ] {
        let other = dir.path().join("other");
        std::fs::set_permissions(&other, std::fs::Permissions::from_mode(0o000)).unwrap();
        let (_, said) = rasp(&app, command);
        std::fs::set_permissions(&other, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(skipped(&said).len(), 0, "{command:?}: {said}");
    }
}

#[test]
fn every_file_of_an_affected_package_is_checked() {
    let dir = repository(&[
        WORKSPACE,
        ("packages/a/package.json", "{ \"name\": \"a\" }\n"),
        ("packages/a/.github/c.txt", SPACES),
        ("packages/a/one.txt", SPACES),
        ("packages/b/package.json", "{ \"name\": \"b\" }\n"),
        ("packages/b/two.txt", SPACES),
        ("packages/c/package.json", "{ \"name\": \"c\" }\n"),
        ("packages/c/three.txt", SPACES),
        ("packages/c/moved.txt", "a line of text to move\n"),
    ]);
    let root = dir.path();
    let nested = root.join("packages/a/nested");
    write(&nested, &[("ok.txt", "text\n"), ("shut/inside", "")]);
    git(&nested, &["init", "-q"]);
    git(&nested, &["add", "."]);
    git(&nested, &["commit", "-qm", "first"]);
    write(root, &[("packages/a/new.txt", SPACES)]);
    let args = ["check", "--affected", "HEAD"];
    let (found, _) = rasp(root, &args);
    for name in [".github/c.txt", "one.txt", "new.txt"] {
        assert!(found.contains(&format!("packages/a/{name}")), "{found}");
    }
    assert!(!found.contains("two.txt"), "{found}");
    if let Some(said) = said_with_mode(root, "packages/a/nested/shut", 0o000, &args) {
        assert!(said.contains("skipped packages/a/nested/shut: "), "{said}");
    }
    assert!(!found.contains("three.txt"), "{found}");
    git(
        root,
        &["mv", "packages/c/moved.txt", "packages/a/moved.txt"],
    );
    let (found, _) = rasp(root, &args);
    assert!(found.contains("packages/c/three.txt"), "{found}");
}

#[test]
fn every_selected_file_is_checked_whatever_its_name() {
    let names = [
        "plain.txt",
        "two words.txt",
        "\u{e4}.txt",
        "\u{65e5}\u{672c}.txt",
        "a\"quote.txt",
        "back\\slash.txt",
        "tab\t.txt",
        "new\nline.txt",
    ];
    let dir = repository(&[]);
    let root = dir.path();
    write(root, &names.map(|name| (name, SPACES)));
    git(root, &["add", "."]);
    for scope in [["--staged"].as_slice(), &["--changed", "HEAD"]] {
        let args = [&["check", "--format", "json"], scope].concat();
        let (report, _) = rasp(root, &args);
        let report: serde_json::Value = serde_json::from_str(&report).unwrap();
        let found = report["diagnostics"].as_array().unwrap().len();
        assert_eq!(found, names.len(), "{scope:?}: {report}");
    }
}
