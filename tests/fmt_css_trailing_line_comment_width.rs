#![cfg(feature = "js")]

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const SCSS: &str = ".a {
  left: calc(-1 * var(--spacing--4xs)); // Hide link border under card border so it's not visible
  left: calc(-1 * var(--spacing--4xs)); /* Hide link border under card border so it's not visible */
  left: calc(-1 * var(--x)); // short
  left: translate(-1px, var(--spacing--4xs)); // Hide link border under card border so it's visible
  color: rgba(0, 0, 0, 0.5); // Hide link border under card border so it's not visible when hovered
  margin: 0 auto; // Hide link border under card border so it's not visible when hovered or focused
  // own line
  left: calc(-1 * var(--spacing--4xs));
}
";

const LESS: &str = "@w: 1px;
.a {
  left: calc(-1 * var(--spacing--4xs)); // Hide link border under card border so it is not visible
  color: fade(@black, 50%); // Hide link border under card border so it is not visible when hovered
  margin: 0 auto; // short
}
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
fn trailing_line_comments_count_toward_the_scss_line_width() {
    assert_matches_prettier("comments.scss", SCSS);
}

#[test]
fn trailing_line_comments_count_toward_the_less_line_width() {
    assert_matches_prettier("comments.less", LESS);
}
