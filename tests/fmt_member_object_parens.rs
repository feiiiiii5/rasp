#![cfg(feature = "js")]

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const TS: &str = r#"const first = (item?.someDirectories ?? group.state.someDirectoriesaaaaaaaaaaaaaaaaaaa)?.[0];
(g.someEditor_channels ?? (g.someEditor_channels = {}))[channelIdentifier] = (host) => { a(); };
const tag = (response.items.find((x) => x[0].toLowerCase() === "tag aaaaaaaaaaaaa") ?? [])[1]?.trim();
const next = (controls === this._previousaaaaaaaaaaaaaaaaaaaaaa ? this._nextControls : this._previous)[0] ?? this._view;
const text = (response.items.find((x) => x[0].toLowerCase() === "tag aaaaaaaaaaaaaaaaaaaaaaa") ?? []).trim();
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

fn run(program: &Path, prefix: &[&str], name: &str, text: &str) -> Output {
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

fn format_stdin(program: &Path, prefix: &[&str], name: &str, text: &str) -> String {
    let output = run(program, prefix, name, text);
    assert_eq!(
        output.status.code(),
        Some(0),
        "{} refused {name}: {}",
        program.display(),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn assert_matches_prettier(name: &str, text: &str) {
    let rasp = Path::new(env!("CARGO_BIN_EXE_rasp"));
    let expected = format_stdin(&prettier(), &[], name, text);
    let actual = format_stdin(rasp, &["fmt"], name, text);
    assert_eq!(actual, expected, "{name}");
    let again = format_stdin(rasp, &["fmt"], name, &actual);
    assert_eq!(again, actual, "{name} changes on a second run");
}

#[test]
fn computed_member_objects_break_without_paren_lines() {
    assert_matches_prettier("member.ts", TS);
}
