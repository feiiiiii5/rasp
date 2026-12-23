#![cfg(feature = "js")]

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const SETTLED: &[&str] = &[
    "* Grouping:\n\n    `GROUP BY GROUPING SETS(\n        (warehouse, product), \n        (warehouse))`.\n",
    "- a `b(\n    c,\n        d)` e\n",
    "- a `b(\n                                                                      c)` d\n",
    "1. a `b(\n      c)` d\n",
    "10. a `b(\n      c)` d\n",
    "- a `b\n   c` d\n",
    "- a `b\n  c` d\n",
    "- a\n  - b `c(\n         d)` e\n",
    "- a\n\n  > b `c(\n  >     d)` e\n",
    "> - a `b(\n>       c)` d\n",
    "> a `b(\n>     c)` d\n",
    "a `b(\n      c)` d\n",
    "- [ ] a `b(\n        c)` d\n",
];

const KEPT: &[&str] = &[
    "- a `b(\n      - c)` d\n",
    "- a `b(\n      1. c)` d\n",
    "- a `b(\n      # c)` d\n",
    "- a `b(\n      > c)` d\n",
    "- a `b(\n      ---\nc)` d\n",
    "- a `b(\n      <div>\nc)` d\n",
    "[^1]:\n    a `b(\n        - c)` d\n",
    "- a\n  - b `c(\n        - d)` e\n",
    "1. a `b\n   2. c` d\n",
    "> a `b\n> 2. c` d\n",
    "> - a `b(\n>       - c)` d\n",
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

fn run(program: &Path, prefix: &[&str], text: &str) -> String {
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

fn rasp(text: &str) -> String {
    run(Path::new(env!("CARGO_BIN_EXE_rasp")), &["fmt"], text)
}

#[test]
fn indented_code_span_lines_settle_in_one_run() {
    let prettier = prettier();
    let mut wrong = Vec::new();
    for source in SETTLED {
        let once = rasp(source);
        let twice = rasp(&once);
        if once != twice {
            wrong.push(format!("{source}first:\n{once}second:\n{twice}"));
        }
        let checked = run(&prettier, &[], &once);
        if once != checked {
            wrong.push(format!("{source}rasp:\n{once}prettier:\n{checked}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn a_footnote_with_an_indented_code_span_line_settles_in_one_run() {
    let once = rasp("[^1]: a `b(\n        c)` d\n");
    assert_eq!(once, "[^1]:\n    a `b(\nc)` d\n");
    assert_eq!(rasp(&once), once);
}

#[test]
fn a_code_span_line_that_would_open_a_block_keeps_its_indent() {
    for source in KEPT {
        assert_eq!(rasp(source), *source);
    }
}
