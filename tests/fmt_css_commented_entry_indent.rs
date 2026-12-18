#![cfg(feature = "js")]

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const LISTS: &str = ".a {
  background-image:
    linear-gradient(89deg, red 6.35%, blue 90.29%),
    // dots
    conic-gradient(from 0deg at 2px 2px, transparent 75%, var(--agent-card--header-dot-color) 75% 100%),
    // short fn
    rgb(1, 2, 3),
    // word
    red,
    /* block */
    conic-gradient(from 0deg at 2px 2px, transparent 75%, var(--agent-card--header-dot-color) 75% 100%),
    // two words
    url(a.png) no-repeat;
}
";

const POSITIONS: &str = ".a {
  background-image:
    // first
    conic-gradient(from 0deg at 2px 2px, transparent 75%, var(--agent-card--header-dot-color) 75% 100%),
    // multi
    url(a.png) no-repeat conic-gradient(from 0deg at 2px 2px, transparent 75%, var(--agent-card--header-dot-color) 75% 100%),
    /* short */ rgb(1, 2, 3),
    /* glued */ conic-gradient(from 0deg at 2px 2px, transparent 75%, var(--agent-card--header-dot-color) 75% 100%);
  transition: opacity 1s ease, // c
    transform 1s ease;
}
$list: a,
  // c
  conic-gradient(from 0deg at 2px 2px, transparent 75%, var(--agent-card--header-dot-color) 75% 100%);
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
fn commented_list_entries_indent_their_function_arguments() {
    assert_matches_prettier("lists.scss", LISTS);
}

#[test]
fn first_and_multi_part_commented_entries_keep_their_indent() {
    assert_matches_prettier("positions.scss", POSITIONS);
}
