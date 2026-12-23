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
fn go_vet_findings_survive_a_module_without_packages() {
    let (_dir, root) = project(&[
        ("app/go.mod", "module example.com/app\n\ngo 1.22\n"),
        ("app/main.go", "package main\n\nfunc main() {}\n"),
        ("docs/go.mod", "module example.com/docs\n\ngo 1.22\n"),
    ]);
    let empty_module = r#"if [ "$1" = vet ] && [ "${PWD##*/}" = docs ]; then
  echo 'go: warning: "./..." matched no packages' >&2
  echo 'no packages to vet' >&2
  exit 1
fi
"#;
    let go = script(&root, "fake-go", &format!("{empty_module}{VET}"));
    let (code, stdout, stderr) = lint(&root, &["."], &[("RASP_GO", &go)]);
    assert_eq!(code, Some(1), "{stdout}{stderr}");
    assert!(stdout.contains("govet/printf"), "{stdout}{stderr}");
    assert!(!stderr.contains("go vet could not"), "{stderr}");
}

#[test]
fn a_no_packages_warning_does_not_hide_a_go_vet_error() {
    let (_dir, root, _) = go_project();
    let go = script(
        &root,
        "broken-go",
        r#"echo 'go: warning: "./..." matched no packages' >&2
echo 'go: build failed for a different module' >&2
exit 1
"#,
    );
    let (code, stdout, stderr) = lint(&root, &["."], &[("RASP_GO", &go)]);
    assert_eq!(code, Some(0), "{stdout}{stderr}");
    assert!(stderr.contains("go vet could not run"), "{stderr}");
    assert!(
        stderr.contains("build failed for a different module"),
        "{stderr}"
    );
}

#[test]
fn go_compile_errors_are_findings_next_to_those_of_other_packages() {
    let (_dir, root, _) = go_project();
    let compile = r#"if [ "$1" = vet ]; then
  echo '# example.com/app/api [example.com/app/api.test]' >&2
  echo 'vet: api/a.go:3:23: undefined: missing' >&2
  echo '# example.com/app/db' >&2
  echo 'db/b.go:4:1: missing return' >&2
  echo 'db/b.go:4:1: missing return' >&2
fi
"#;
    let alone = script(&root, "alone-go", &format!("{compile}[ \"$1\" = mod ]\n"));
    let both = script(&root, "both-go", &format!("{compile}{VET}"));
    let clean = script(
        &root,
        "clean-go",
        &format!("[ \"$1\" = vet ] && echo '{{}}'\n{compile}[ \"$1\" = mod ]\n"),
    );
    for (go, printf) in [(alone, false), (both, true), (clean, false)] {
        let (code, stdout, stderr) = lint(
            &root,
            &["--output-format", "json", "."],
            &[("RASP_GO", &go)],
        );
        assert_eq!(code, Some(1), "{stdout}{stderr}");
        let report: serde_json::Value = serde_json::from_str(&stdout).unwrap();
        assert_eq!(report["summary"]["complete"], true, "{stdout}{stderr}");
        let found: Vec<String> = report["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|d| d["rule"] == "govet/compile")
            .map(|d| {
                format!(
                    "{}:{}:{} {}",
                    d["path"].as_str().unwrap(),
                    d["line"],
                    d["column"],
                    d["message"].as_str().unwrap()
                )
            })
            .collect();
        assert_eq!(
            found,
            [
                "api/a.go:3:23 undefined: missing",
                "db/b.go:4:1 missing return"
            ]
        );
        assert_eq!(stdout.contains("govet/printf"), printf, "{stdout}");
    }
}

#[test]
fn a_go_package_that_vet_cannot_build_is_reported_next_to_the_findings() {
    let (_dir, root, _) = go_project();
    let broken = r#"if [ "$1" = vet ]; then
  echo '# runtime/cgo' >&2
  echo 'cgo: C compiler "gcc" not found' >&2
  echo '# example.com/dep' >&2
  echo '/elsewhere/dep.go:3:4: undefined: gone' >&2
  echo '# example.com/app/api' >&2
  echo 'api/a.go:3:23: not enough arguments in call to f' >&2
  echo '	have ()' >&2
  echo '	want (int)' >&2
fi
"#;
    let go = script(&root, "fake-go", &format!("{broken}{VET}"));
    let (_, stdout, stderr) = lint(&root, &["."], &[("RASP_GO", &go)]);
    assert!(stdout.contains("govet/printf"), "{stdout}{stderr}");
    assert!(
        stdout.contains("not enough arguments in call to f; have (); want (int)"),
        "{stdout}{stderr}"
    );
    assert!(!stdout.contains("elsewhere"), "{stdout}{stderr}");
    assert!(
        stderr.contains("could not lint go.mod: go vet failed in")
            && stderr.contains("C compiler \"gcc\" not found"),
        "{stderr}"
    );
}

#[test]
fn a_compile_error_in_the_root_package_of_a_nested_module_has_the_path_of_its_file() {
    let (_dir, root) = project(&[
        ("svc/go.mod", "module example.com/svc\n\ngo 1.22\n"),
        ("svc/main.go", "package main\n\nfunc main() { gone() }\n"),
    ]);
    let go = script(
        &root,
        "fake-go",
        r#"if [ "$1" = vet ]; then
  echo '# example.com/svc' >&2
  echo 'vet: ./main.go:3:15: undefined: gone' >&2
  echo '	have (int | string)' >&2
  echo 'In file included from ./a.h:1,' >&2
  echo '                 from ./main.go:3:' >&2
  echo './main.go:3:11: fatal error: nope.h: No such file or directory' >&2
  echo '    3 | // #include <nope.h>' >&2
  echo '      |           ^~~~~~~~' >&2
  echo 'compilation terminated.' >&2
  echo '1 error generated.' >&2
  exit 1
fi
"#,
    );
    let (code, stdout, stderr) = lint(
        &root,
        &["--output-format", "concise", "."],
        &[("RASP_GO", &go)],
    );
    assert_eq!(code, Some(1), "{stdout}{stderr}");
    assert!(
        stdout.contains(
            "svc/main.go:3:11: error [govet/compile] fatal error: nope.h: No such file or directory\nsvc/main.go:3:15: error [govet/compile] undefined: gone; have (int | string)\n"
        ),
        "{stdout}{stderr}"
    );
    assert!(!stderr.contains("could not lint"), "{stderr}");
}

#[test]
fn a_go_package_that_fails_with_only_a_heading_is_reported() {
    let (_dir, root, _) = go_project();
    let broken = r#"if [ "$1" = vet ]; then
  echo '# example.com/app/api' >&2
  echo 'cgo: gcc errors for preamble:' >&2
  echo '	no such tool' >&2
  echo '# example.com/app/web' >&2
  echo 'web/a.go:3:23: undefined: gone' >&2
fi
"#;
    let go = script(&root, "fake-go", &format!("{broken}{VET}"));
    let (_, stdout, stderr) = lint(&root, &["."], &[("RASP_GO", &go)]);
    assert!(stdout.contains("govet/printf"), "{stdout}{stderr}");
    assert!(
        stderr.contains("could not lint go.mod: go vet failed in")
            && stderr.contains("cgo: gcc errors for preamble:"),
        "{stderr}"
    );
}

#[test]
fn a_go_module_that_cannot_be_checked_keeps_the_findings_of_the_others() {
    let (_dir, root) = project(&[
        ("a/go.mod", "module example.com/a\n\ngo 1.22\n"),
        ("a/main.go", "package main\n\nfunc main() {}\n"),
        ("b/go.mod", "module example.com/b\n\ngo 1.22\n"),
        ("b/main.go", "package main\n\nfunc main() {\n}\n"),
    ]);
    let broken = r#"if [ "$1" = vet ] && [ "${PWD##*/}" = a ]; then
  echo 'main.go:3:2: module lookup disabled by GOPROXY=off' >&2
  exit 1
fi
"#;
    let go = script(&root, "fake-go", &format!("{broken}{VET}"));
    let (code, stdout, stderr) = lint(&root, &["."], &[("RASP_GO", &go)]);
    assert_eq!(code, Some(1), "{stdout}{stderr}");
    assert!(stdout.contains("b/main.go"), "{stdout}{stderr}");
    assert!(stdout.contains("govet/printf"), "{stdout}{stderr}");
    assert!(
        stderr.contains("warning: go vet could not lint a/go.mod: go vet failed in"),
        "{stderr}"
    );
}

#[test]
fn go_vet_findings_survive_a_go_mod_tidy_that_cannot_run() {
    let (_dir, root, _) = go_project();
    let offline = r#"if [ "$1" = mod ]; then
  echo 'go: example.com/dep@v1.0.0: module lookup disabled by GOPROXY=off' >&2
  exit 1
fi
"#;
    let go = script(&root, "fake-go", &format!("{offline}{VET}"));
    let (code, stdout, stderr) = lint(&root, &["."], &[("RASP_GO", &go)]);
    assert_eq!(code, Some(1), "{stdout}{stderr}");
    assert!(stdout.contains("govet/printf"), "{stdout}{stderr}");
    assert!(
        stderr.contains("warning: go vet could not lint go.mod: go mod tidy failed in"),
        "{stderr}"
    );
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

#[test]
fn c_warnings_of_a_clean_go_vet_are_not_errors() {
    let (_dir, root, _) = go_project();
    let warned = r#"if [ "$1" = vet ]; then
  echo '# example.com/app' >&2
  echo "./main.go:7:39: warning: incompatible pointer types initializing 'int *' with an expression of type 'long *' [-Wincompatible-pointer-types]" >&2
  echo '    7 | long l = 5; int *p = &l;' >&2
  echo '      |                      ^~' >&2
  echo './main.go:3:2: warning: "careful here" [-W#warnings]' >&2
  echo './main.go:2:1: note: expanded from here' >&2
  echo '1 warning generated.' >&2
  echo '{}' >&2
fi
"#;
    let go = script(&root, "warning-go", warned);
    let (code, stdout, stderr) = lint(&root, &["."], &[("RASP_GO", &go)]);
    assert!(!stdout.contains("govet/compile"), "{stdout}{stderr}");
    assert!(!stderr.contains("go vet failed"), "{stdout}{stderr}");
    assert_eq!(code, Some(0), "{stdout}{stderr}");
}

#[test]
fn a_c_warning_next_to_a_go_error_is_not_an_error() {
    let (_dir, root, _) = go_project();
    let mixed = r#"if [ "$1" = vet ]; then
  echo '# example.com/app' >&2
  echo './main.go:7:39: warning: unused variable [-Wunused-variable]' >&2
  echo 'vet: ./main.go:3:2: undefined: missing' >&2
  exit 1
fi
"#;
    let go = script(&root, "mixed-go", mixed);
    let (code, stdout, stderr) = lint(&root, &["."], &[("RASP_GO", &go)]);
    assert!(stdout.contains("undefined: missing"), "{stdout}{stderr}");
    assert!(!stdout.contains("unused variable"), "{stdout}{stderr}");
    assert_eq!(code, Some(1), "{stdout}{stderr}");
}
