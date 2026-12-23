use std::path::Path;
use std::process::Command;

fn names() -> Vec<&'static str> {
    let mut names = vec![
        "plain.py",
        "a b.py",
        "\u{e9}\u{4e2d}\u{6587}.py",
        "[x].py",
        "-d.py",
    ];
    if cfg!(unix) {
        names.extend(["q\"q.py", "t\tt.py", "back\\slash.py", "two\nlines.py"]);
    }
    names
}

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .args([
            "-c",
            "user.name=dev",
            "-c",
            "user.email=dev@example.com",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {out:?}");
}

fn checked(dir: &Path, args: &[&str]) -> u64 {
    let out = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(args)
        .args(["--format", "json"])
        .current_dir(dir)
        .env("RASP_NO_CACHE", "1")
        .output()
        .unwrap();
    let report: serde_json::Value = serde_json::from_slice(&out.stdout)
        .unwrap_or_else(|error| panic!("{args:?}: {error}: {out:?}"));
    report["filesChecked"].as_u64().unwrap()
}

#[test]
fn changed_and_staged_files_are_found_whatever_their_name() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git(root, &["init", "-q", "-b", "main"]);
    std::fs::write(
        root.join("package.json"),
        "{ \"name\": \"all\", \"workspaces\": [\"app\"] }\n",
    )
    .unwrap();
    std::fs::create_dir_all(root.join("app")).unwrap();
    std::fs::write(root.join("app/package.json"), "{ \"name\": \"app\" }\n").unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-q", "-m", "base"]);
    let expected = names().len() as u64;
    for name in names() {
        std::fs::write(root.join("app").join(name), "x = 1 \n").unwrap();
    }
    assert_eq!(
        checked(root, &["check", "--changed"]),
        expected,
        "untracked"
    );
    assert_eq!(checked(root, &["lint", "--changed"]), expected, "lint");
    git(root, &["add", "."]);
    for args in [
        ["check", "--staged"],
        ["check", "--changed"],
        ["spell", "--staged"],
        ["lint", "--staged"],
    ] {
        assert_eq!(checked(root, &args), expected, "{args:?}");
    }
}

#[test]
fn a_package_is_affected_by_a_file_of_any_name() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git(root, &["init", "-q", "-b", "main"]);
    std::fs::write(
        root.join("package.json"),
        "{ \"name\": \"all\", \"workspaces\": [\"app\"] }\n",
    )
    .unwrap();
    std::fs::create_dir_all(root.join("app")).unwrap();
    std::fs::write(root.join("app/package.json"), "{ \"name\": \"app\" }\n").unwrap();
    let file = root.join("app/\u{4e2d}\u{6587}.py");
    std::fs::write(&file, "x = 1\n").unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-q", "-m", "base"]);
    std::fs::write(&file, "x = 2\n").unwrap();
    assert_eq!(checked(root, &["check", "--affected"]), 2);
}
