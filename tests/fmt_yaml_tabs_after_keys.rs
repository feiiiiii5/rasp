#![cfg(feature = "js")]

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const SOURCE: &str = "a:\tb
b:\t\t-1
c:\t\t\td e
f:
  g:\th
  i:\ttrue
j: { k:\tl, m:\t\tn }
o: [p:\tq]
u: { ? x
  :\ty }
r:\ts # t
\"v\":\tw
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

fn format_stdin(program: &Path, prefix: &[&str], name: &str, text: &str) -> Output {
    let dir = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let root = dir.path();
    std::fs::create_dir_all(root.join(".git")).unwrap_or_else(|error| panic!("{error}"));
    let mut child = Command::new(program)
        .args(prefix)
        .args(["--stdin-filepath", name])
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

fn assert_matches_prettier(name: &str, text: &str) {
    let prettier = prettier();
    let rasp = PathBuf::from(env!("CARGO_BIN_EXE_rasp"));
    let expected = format_stdin(&prettier, &[], name, text);
    assert_eq!(
        expected.status.code(),
        Some(0),
        "prettier refused {name}: {}",
        String::from_utf8_lossy(&expected.stderr)
    );
    let actual = format_stdin(&rasp, &["fmt"], name, text);
    assert_eq!(
        actual.status.code(),
        Some(0),
        "rasp refused {name}: {}",
        String::from_utf8_lossy(&actual.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&actual.stdout),
        String::from_utf8_lossy(&expected.stdout)
    );
}

#[test]
fn tabs_may_separate_a_key_from_its_value() {
    assert_matches_prettier("input.yaml", SOURCE);
}

#[test]
fn a_tab_cannot_indent_a_mapping_below_an_explicit_key() {
    let output = format_stdin(
        Path::new(env!("CARGO_BIN_EXE_rasp")),
        &["fmt"],
        "input.yaml",
        "? a\n:\tb: c\n",
    );
    assert!(!output.status.success());
}

#[test]
fn a_block_cannot_start_after_a_tab_on_the_line_of_its_key() {
    for text in ["a:\t- b\n", "a:\tb: c\n", "a:\t? b\n", "{ a:\t- b }\n"] {
        let output = format_stdin(
            Path::new(env!("CARGO_BIN_EXE_rasp")),
            &["fmt"],
            "input.yaml",
            text,
        );
        assert_eq!(output.status.code(), Some(2), "rasp accepted {text:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("Syntax error"),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}
