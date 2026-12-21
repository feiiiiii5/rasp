#![cfg(feature = "js")]

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const SOURCES: &[&str] = &[
    "- a\n  <!--\n  text\n  \n  more\n  --> tail\n",
    "- a\n  <!--\n  text\n\n  more\n  --> tail\n",
    "- a\n  - b\n    <!--\n    text\n\n    more\n    --> tail\n",
    "> <!--\n> text\n>\n> more\n> --> tail\n",
    "> - a\n>   <!--\n>   text\n>\n>   more\n>   --> tail\n",
    "- a\n  <!--\n  text\n  \n  more\n  -->\n",
    " - #### Notes:\n  \n  <!--\n  text\n  \n  more\n  --> (#1, @someone)\n  - next\n",
];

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
        .args(["--stdin-filepath", "guide.md"])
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

fn formatted(program: &Path, prefix: &[&str], text: &str) -> String {
    let output = format_stdin(program, prefix, text);
    assert_eq!(
        output.status.code(),
        Some(0),
        "{} refused {text:?}: {}",
        program.display(),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap_or_else(|error| panic!("{error}"))
}

#[test]
fn blank_lines_in_html_blocks_inside_containers_match_prettier_and_stay_put() {
    let prettier = prettier();
    let rasp = PathBuf::from(env!("CARGO_BIN_EXE_rasp"));
    for source in SOURCES {
        let once = formatted(&rasp, &["fmt"], source);
        assert_eq!(once, formatted(&prettier, &[], source), "{source:?}");
        assert_eq!(
            formatted(&rasp, &["fmt"], &once),
            once,
            "second pass of {source:?}"
        );
    }
}
