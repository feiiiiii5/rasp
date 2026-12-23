#![cfg(unix)]

use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::process::Command;

const KTLINT: &str = r#"#!/bin/sh
case "$*" in *-version*) exit 0 ;; esac
report=
format=
reports=
for arg in "$@"; do
  case "$arg" in
    --reporter=json,output=*) report="${arg#--reporter=json,output=}" ;;
    --format) format=yes ;;
    *.kt)
      if grep -q broken "$arg"; then
        reports="$reports${reports:+,}{\"file\":\"$PWD/$arg\",\"errors\":[{\"line\":1,\"column\":1,\"message\":\"Not a valid Kotlin file\",\"rule\":\"\"}]}"
      elif [ -n "$format" ]; then
        case "$arg" in
          *Bad.kt) echo broken > "$arg" ;;
          *) echo formatted > "$arg" ;;
        esac
      fi ;;
  esac
done
echo "[$reports]" > "$report"
"#;

#[test]
fn a_fix_that_ktlint_cannot_read_again_is_not_written() {
    let dir = tempfile::tempdir().unwrap();
    let write = |path: &Path, text: &str| std::fs::write(path, text).unwrap();
    std::fs::create_dir_all(dir.path().join(".git")).unwrap();
    write(&dir.path().join("Bad.kt"), "bad\n");
    write(&dir.path().join("Good.kt"), "good\n");
    let tools = tempfile::tempdir().unwrap();
    let ktlint = tools.path().join("ktlint");
    write(&ktlint, KTLINT);
    std::fs::set_permissions(&ktlint, std::fs::Permissions::from_mode(0o755)).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["lint", "--fix", "."])
        .current_dir(dir.path())
        .env("RASP_JAVA", &ktlint)
        .env("RASP_KTLINT", &ktlint)
        .env("RASP_CACHE_DIR", tools.path().join("cache"))
        .env_remove("GITHUB_ACTIONS")
        .output()
        .unwrap();
    let read = |name: &str| std::fs::read_to_string(dir.path().join(name)).unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(read("Good.kt"), "formatted\n", "{stderr}");
    assert_eq!(read("Bad.kt"), "bad\n", "{stderr}");
}
