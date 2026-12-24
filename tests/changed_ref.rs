use std::path::Path;
use std::process::Command;

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .args(["-c", "user.name=demo", "-c", "user.email=demo@example.com"])
        .args(args)
        .current_dir(dir)
        .env_remove("GIT_DIR")
        .env_remove("GIT_INDEX_FILE")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn feature_branch() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let source = "import os\nx  =  1   \n";
    git(root, &["init", "-q", "-b", "main"]);
    std::fs::write(root.join("old.py"), source).unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-q", "--no-verify", "-m", "old"]);
    git(root, &["checkout", "-q", "-b", "feature"]);
    std::fs::write(root.join("new.py"), source).unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-q", "--no-verify", "-m", "new"]);
    dir
}

fn rasp(dir: &Path, args: &[&str]) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(args)
        .current_dir(dir)
        .env("NO_COLOR", "1")
        .env("RASP_NO_CACHE", "1")
        .env_remove("GITHUB_ACTIONS")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert_ne!(out.status.code(), Some(2), "{args:?}: {stdout}{stderr}");
    stdout + &stderr
}

#[test]
fn changed_takes_a_ref_after_a_space_in_check_lint_and_fmt() {
    let dir = feature_branch();
    for args in [
        &["check", "--changed", "main", "--format", "compact"][..],
        &["lint", "--changed", "main"],
        &["fmt", "--changed", "main", "--check"],
        &["check", "--changed=main", "--format", "compact"],
        &["lint", "--changed=main"],
        &["fmt", "--changed=main", "--check"],
    ] {
        let output = rasp(dir.path(), args);
        assert!(output.contains("new.py"), "{args:?}: {output}");
        assert!(!output.contains("old.py"), "{args:?}: {output}");
    }
}

#[test]
fn changed_followed_by_a_flag_means_head() {
    let dir = feature_branch();
    for args in [
        &["check", "--changed", "--format", "compact"][..],
        &["lint", "--changed", "--exit-zero"],
        &["fmt", "--changed", "--check"],
    ] {
        let output = rasp(dir.path(), args);
        assert!(!output.contains("new.py"), "{args:?}: {output}");
        assert!(!output.contains("old.py"), "{args:?}: {output}");
    }
}

#[test]
fn a_ref_is_never_taken_for_a_file_of_that_name() {
    let dir = feature_branch();
    let root = dir.path();
    std::fs::write(root.join("HEAD"), "a file\n").unwrap();
    std::fs::write(root.join("main"), "a file\n").unwrap();
    std::fs::write(root.join("release"), "a file\n").unwrap();
    std::fs::write(
        root.join("package.json"),
        "{ \"name\": \"all\", \"workspaces\": [\"app\"] }\n",
    )
    .unwrap();
    std::fs::create_dir_all(root.join("app")).unwrap();
    std::fs::write(root.join("app/package.json"), "{ \"name\": \"app\" }\n").unwrap();
    std::fs::write(root.join("app/app.py"), "x = 1\n").unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-q", "--no-verify", "-m", "names"]);
    std::fs::write(root.join("app/app.py"), "x  =  2\n").unwrap();
    for args in [
        &["fmt", "--check", "--changed"][..],
        &["fmt", "--check", "--changed=main"],
        &["fmt", "--check", "--affected"],
        &["fmt", "--check", "--affected=main"],
    ] {
        let output = rasp(root, args);
        assert!(output.contains("app.py"), "{args:?}: {output}");
    }
    for flag in ["--changed=release", "--affected=release"] {
        let out = Command::new(env!("CARGO_BIN_EXE_rasp"))
            .args(["fmt", "--check", flag])
            .current_dir(root)
            .env("RASP_NO_CACHE", "1")
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(2), "{flag}: {out:?}");
    }
}
