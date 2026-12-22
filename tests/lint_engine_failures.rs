#![cfg(unix)]

use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn project(files: &[(&str, &str)]) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let status = Command::new("git")
        .args(["init", "-q"])
        .current_dir(&root)
        .status()
        .unwrap();
    assert!(status.success());
    for (rel, text) in files {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    (dir, root)
}

fn script(root: &Path, name: &str, body: &str) -> PathBuf {
    let path = root.join(name);
    std::fs::write(&path, format!("#!/bin/sh\n{body}")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

fn lint(root: &Path, args: &[&str], env: &[(&str, &Path)]) -> (Option<i32>, String, String) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_rasp"));
    _ = command
        .arg("lint")
        .args(args)
        .current_dir(root)
        .env("NO_COLOR", "1")
        .env_remove("GITHUB_ACTIONS")
        .env_remove("GOPROXY")
        .env_remove("GOTOOLCHAIN");
    for (key, value) in env {
        _ = command.env(key, value);
    }
    let Output {
        status,
        stdout,
        stderr,
    } = command.output().unwrap();
    (
        status.code(),
        String::from_utf8_lossy(&stdout).into_owned(),
        String::from_utf8_lossy(&stderr).into_owned(),
    )
}

#[test]
fn an_engine_that_cannot_run_on_a_discovered_file_is_a_warning() {
    let (_dir, root) = project(&[("app.py", "import os\n"), ("Dockerfile", "FROM alpine\n")]);
    let broken = script(
        &root,
        "broken-hadolint",
        "echo 'config is invalid' >&2\nexit 1\n",
    );
    let (code, stdout, stderr) = lint(&root, &["."], &[("RASP_HADOLINT", &broken)]);
    assert_eq!(code, Some(1), "{stdout}{stderr}");
    assert!(stdout.contains("F401"), "{stdout}");
    assert!(
        stderr.contains(
            "warning: hadolint could not run, so its files were not linted: hadolint failed: config is invalid"
        ),
        "{stderr}"
    );
    assert!(!stderr.contains("rasp: hadolint"), "{stderr}");
}

#[test]
fn an_engine_that_cannot_run_on_a_file_named_on_the_command_line_fails_the_run() {
    let (_dir, root) = project(&[("Dockerfile", "FROM alpine\n")]);
    let broken = script(
        &root,
        "broken-hadolint",
        "echo 'config is invalid' >&2\nexit 1\n",
    );
    let (code, _, stderr) = lint(&root, &["Dockerfile"], &[("RASP_HADOLINT", &broken)]);
    assert_eq!(code, Some(2), "{stderr}");
    assert!(
        stderr.contains("rasp: hadolint failed: config is invalid"),
        "{stderr}"
    );
    let (code, _, stderr) = lint(&root, &[], &[("RASP_HADOLINT", &broken)]);
    assert_eq!(code, Some(0), "{stderr}");
}

const VET: &str = r#"case "$1" in
vet)
  echo "$GOPROXY $GOTOOLCHAIN" > "$(dirname "$0")/go-env.txt"
  echo 'go: downloading example.com/dep v1.0.0' >&2
  echo '# example.com/app' >&2
  printf '{\n\t"example.com/app": {\n\t\t"printf": [\n\t\t\t{\n\t\t\t\t"posn": "%s/main.go:3:2",\n\t\t\t\t"message": "fmt.Printf call needs 1 arg but has 0 args"\n\t\t\t}\n\t\t]\n\t}\n}\n' "$PWD" >&2
  exit 1
  ;;
mod) exit 0 ;;
esac
exit 0
"#;

fn go_project() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let (dir, root) = project(&[
        ("go.mod", "module example.com/app\n\ngo 1.22\n"),
        ("main.go", "package main\n\nfunc main() {\n}\n"),
    ]);
    let go = script(&root, "fake-go", VET);
    (dir, root, go)
}

#[test]
fn go_vet_findings_survive_download_lines_on_stderr() {
    let (_dir, root, go) = go_project();
    let (code, stdout, stderr) = lint(&root, &["."], &[("RASP_GO", &go)]);
    assert!(stdout.contains("govet/printf"), "{stdout}{stderr}");
    assert!(!stderr.contains("go vet"), "{stderr}");
    assert_eq!(code, Some(1), "{stdout}{stderr}");
}

#[test]
fn go_runs_offline_unless_online_is_passed() {
    let (_dir, root, go) = go_project();
    let seen = root.join("go-env.txt");
    let (first, _, _) = lint(&root, &["."], &[("RASP_GO", &go)]);
    assert_eq!(first, Some(1));
    assert_eq!(std::fs::read_to_string(&seen).unwrap().trim(), "off local");
    let (online, _, _) = lint(&root, &["--online", "."], &[("RASP_GO", &go)]);
    assert_eq!(online, Some(1));
    assert_eq!(std::fs::read_to_string(&seen).unwrap().trim(), "");
}

#[test]
fn go_that_needs_a_download_says_how_to_fix_it() {
    let (_dir, root, _) = go_project();
    let go = script(
        &root,
        "offline-go",
        "echo 'go: example.com/dep@v1.0.0: module lookup disabled by GOPROXY=off' >&2\nexit 1\n",
    );
    let (code, stdout, stderr) = lint(&root, &["."], &[("RASP_GO", &go)]);
    assert_eq!(code, Some(0), "{stdout}{stderr}");
    assert!(
        stderr.contains(
            "warning: go vet could not run, so its files were not linted: go vet failed in"
        ),
        "{stderr}"
    );
    assert!(stderr.contains("module lookup disabled by GOPROXY=off; rasp lint runs Go offline, so run `go mod download` first or pass --online"), "{stderr}");
}

#[cfg(feature = "sql")]
#[test]
fn a_sql_file_that_is_not_utf8_leaves_the_other_sql_files_linted() {
    let (_dir, root) = project(&[("good.sql", "SELECT a  from t\n")]);
    std::fs::write(root.join("latin.sql"), b"SELECT 'cafe\xe9'\n").unwrap();
    for args in [&["."][..], &["--fix", "."][..]] {
        std::fs::write(root.join("good.sql"), "SELECT a  from t\n").unwrap();
        let (_, stdout, stderr) = lint(&root, args, &[]);
        assert!(
            stderr.contains("sqruff could not lint latin.sql: stream did not contain valid UTF-8"),
            "{args:?}: {stderr}"
        );
        if args.contains(&"--fix") {
            assert_eq!(
                std::fs::read_to_string(root.join("good.sql")).unwrap(),
                "SELECT a FROM t\n"
            );
        } else {
            assert!(stdout.contains("sqruff/CP01"), "{stdout}");
        }
    }
}

#[test]
fn a_fixer_that_cannot_run_leaves_the_other_languages_fixed_and_reported() {
    let (_dir, root) = project(&[
        ("app.py", "import os\nx = y\n"),
        ("app.rb", "x = 1\n"),
        ("other.rb", "x = 1\n"),
    ]);
    let broken = script(
        &root,
        "broken-rubocop",
        "echo 'Unable to find gem rubocop-example' >&2\necho 'config_loader.rb:385: in gem' >&2\nexit 2\n",
    );
    let env: &[(&str, &Path)] = &[("RASP_RUBOCOP", &broken)];
    let (code, stdout, stderr) = lint(&root, &["--fix", "."], env);
    assert_eq!(code, Some(1), "{stdout}{stderr}");
    assert_eq!(
        std::fs::read_to_string(root.join("app.py")).unwrap(),
        "x = y\n"
    );
    assert!(stdout.contains("F821"), "{stdout}");
    assert_eq!(
        stderr
            .lines()
            .filter(|line| line.contains("rubocop"))
            .collect::<Vec<_>>(),
        [
            "warning: rubocop could not run, so its files were not linted: rubocop failed: Unable to find gem rubocop-example"
        ],
        "{stderr}"
    );
    let (code, _, stderr) = lint(&root, &["--fix", "app.rb"], env);
    assert_eq!(code, Some(2), "{stderr}");
}

#[test]
fn a_tool_that_lints_but_cannot_fix_is_named() {
    let (_dir, root) = project(&[("app.py", "import os\n"), ("app.rb", "x = 1\n")]);
    let broken = script(
        &root,
        "broken-rubocop",
        "case \"$*\" in *--autocorrect*) echo 'no space left' >&2; exit 2;; esac\nfor arg; do case \"$arg\" in --out=*) echo '{\"files\":[]}' > \"${arg#--out=}\";; esac; done\n",
    );
    let (code, stdout, stderr) = lint(&root, &["--fix", "."], &[("RASP_RUBOCOP", &broken)]);
    assert_eq!(code, Some(0), "{stdout}{stderr}");
    assert!(
        stderr.contains("warning: rubocop could not fix its files: rubocop --autocorrect"),
        "{stderr}"
    );
    assert!(stdout.contains("incomplete"), "{stdout}");
}
