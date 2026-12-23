#![cfg(feature = "js")]

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const CSS: &str = "a {
  background: url(a.png)-10px 0;
  margin: var(--size)-10px;
  aspect-ratio: 16./ 9;
}
";

const SCSS: &str = r#"a {
  margin: abs($size)-50%;
  margin: ($size)-50%;
  margin: abs($size)-abs($gap);
  margin: "a"-50%;
  margin: (abs($size)-50%) auto;
  margin: 2-50%*$size;
  margin: abs($size)-50%*2px;
  margin: abs($size)--$gap;
  margin: ($size)--2 "a"--$gap;
  margin: $size-"a";
}
"#;

const LESS: &str = r#"a {
  margin: (@size)-50%;
  margin: abs(@size)-abs(@gap);
  margin: @sizes[@large]-50%;
  margin: percentage(0.5)-5% auto;
  margin: abs(@size)-1px;
  margin: abs(@size)-@gap;
  margin: 50%-abs(@size);
  margin: (@size)-50%*2;
  background: url("a.png")-10px 0;
  margin: @size-@gap;
  margin: @size--@gap;
}
"#;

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
fn glued_signs_stay_glued_in_css() {
    assert_matches_prettier("input.css", CSS);
}

#[test]
fn glued_signs_stay_glued_in_scss() {
    assert_matches_prettier("input.scss", SCSS);
}

#[test]
fn glued_signs_stay_glued_in_less() {
    assert_matches_prettier("input.less", LESS);
}
