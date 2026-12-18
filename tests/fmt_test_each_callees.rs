#![cfg(feature = "js")]

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const SOURCE: &str = "describe.each`
  a|b|expected
  ${1}|${1}|${2}
  ${11111}|${2}|${11113}
`(\"returns $expected\", ({ a, b, expected }) => {});
it.only.each`
  a|b|expected
  ${1}|${1}|${2}
  ${11111}|${2}|${11113}
`(\"returns $expected\", ({ a, b, expected }) => {});
xtest.each`
  a|b|expected
  ${1}|${1}|${2}
  ${11111}|${2}|${11113}
`(\"returns $expected\", ({ a, b, expected }) => {});
fit.skip.each`
  a|b|expected
  ${1}|${1}|${2}
  ${11111}|${2}|${11113}
`(\"returns $expected\", ({ a, b, expected }) => {});
fdescribe.only.each`
  a|b|expected
  ${1}|${1}|${2}
  ${11111}|${2}|${11113}
`(\"returns $expected\", ({ a, b, expected }) => {});
test.failing.each`
  a|b|expected
  ${1}|${1}|${2}
  ${11111}|${2}|${11113}
`(\"returns $expected\", ({ a, b, expected }) => {});
it.concurrent.each`
  a|b|expected
  ${1}|${1}|${2}
  ${11111}|${2}|${11113}
`(\"returns $expected\", ({ a, b, expected }) => {});
it.concurrent.only.each`
  a|b|expected
  ${1}|${1}|${2}
  ${11111}|${2}|${11113}
`(\"returns $expected\", ({ a, b, expected }) => {});
test.concurrent.skip.each`
  a|b|expected
  ${1}|${1}|${2}
  ${11111}|${2}|${11113}
`(\"returns $expected\", ({ a, b, expected }) => {});
describe.skip.only.each`
  a|b|expected
  ${1}|${1}|${2}
  ${11111}|${2}|${11113}
`(\"returns $expected\", ({ a, b, expected }) => {});
";

fn prettier() -> PathBuf {
    if let Some(path) = std::env::var_os("RASP_PARITY_PRETTIER") {
        return PathBuf::from(path);
    }
    let names: &[&str] = if cfg!(windows) {
        &["prettier.cmd", "prettier.exe"]
    } else {
        &["prettier"]
    };
    std::env::var_os("PATH")
        .map_or_default(|paths| {
            std::env::split_paths(&paths)
                .flat_map(|dir| names.iter().map(move |name| dir.join(name)))
                .collect::<Vec<_>>()
        })
        .into_iter()
        .find(|path| path.is_file())
        .unwrap_or_else(|| panic!("prettier must be installed to run the parity tests"))
}

fn format_stdin(program: &Path, prefix: &[&str], text: &str) -> Output {
    let dir = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let root = dir.path();
    std::fs::create_dir_all(root.join(".git")).unwrap_or_else(|error| panic!("{error}"));
    let mut child = Command::new(program)
        .args(prefix)
        .args(["--stdin-filepath", "each.test.ts"])
        .current_dir(root)
        .env("NO_COLOR", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|error| panic!("{}: {error}", program.display()));
    child
        .stdin
        .take()
        .unwrap_or_else(|| panic!("no stdin"))
        .write_all(text.as_bytes())
        .unwrap_or_else(|error| panic!("{error}"));
    child
        .wait_with_output()
        .unwrap_or_else(|error| panic!("{error}"))
}

#[test]
fn only_prettiers_each_callees_align_their_tables() {
    let prettier = prettier();
    let rasp = PathBuf::from(env!("CARGO_BIN_EXE_rasp"));
    let expected = format_stdin(&prettier, &[], SOURCE);
    assert_eq!(
        expected.status.code(),
        Some(0),
        "prettier refused the source: {}",
        String::from_utf8_lossy(&expected.stderr)
    );
    let actual = format_stdin(&rasp, &["fmt"], SOURCE);
    assert_eq!(
        actual.status.code(),
        Some(0),
        "rasp refused the source: {}",
        String::from_utf8_lossy(&actual.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&actual.stdout),
        String::from_utf8_lossy(&expected.stdout)
    );
}
