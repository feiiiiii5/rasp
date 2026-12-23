#![cfg(feature = "js")]

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const SOURCE: &str = r#"a {
  background: #ffffff url(/images/a-folder-with-a-long-name/another-folder/sprites.png) no-repeat -21px 1px;
  background: #ffffff url(/images/a-folder-with-a-long-name/another-folder/sprites.png) no-repeat -21px -1px;
  background: #ffffff url(/images/a-folder-with-a-long-name/another-folder/sprites.png) no-repeat 0 -1px;
  background: #ffffff url(/images/a-folder-with-a-long-name/another-folder/sprites.png) no-repeat 121px 1px;
  background: url("/images/a-folder-with-a-long-name/another-folder/sprites.png") no-repeat scroll -108px -1976px;
  background: url("/images/a-folder-with-a-long-name/another-folder/sprites.png") repeat-x scroll -5% -.5em;
  transition:
    background-color 200ms cubic-bezier(0.25, 0.46, 0.45, 0.94) -221.5ms ease-in-out,
    color 1s;
  mask:
    radial-gradient(2rem at 2rem 2rem, #0000 99%, #000000000000000000000000000000000000) -1rem -1rem;
  grid-area: first-name-of-a-line second-name-of-a-line third-name-of-a-line -1 -2 -3;
  margin: -1px -2px -3px -4px;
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
fn negative_numbers_stay_beside_the_value_before_them() {
    assert_matches_prettier("input.css", SOURCE);
}
