#![cfg(feature = "js")]

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const CASES: &[&str] = &[
    "it.fails('a long test name that does not fit on the line with its callback', () => {\n  run()\n})\n",
    "bench('a long test name that does not fit on the line with its callback', () => {\n  run()\n})\n",
    "it.only('a long test name that does not fit on the line with its callback', () => {\n  run()\n})\n",
    "it.concurrent('a long test name that does not fit on the line with its callback', () => {\n  run()\n})\n",
    "describe.concurrent('a long test name that does not fit on the line with its callback', () => {\n  run()\n})\n",
    "test.describe.parallel.only('a long test name that does not fit on the line with its callback', () => {\n  run()\n})\n",
    "test.describe.skip('a long test name that does not fit on the line with its callback', () => {\n  run()\n})\n",
    "test.step('a long test name that does not fit on the line with its callback', () => {\n  run()\n})\n",
    "Deno.test('a long test name that does not fit on the line with its callback', () => {\n  run()\n})\n",
    "skip.foo('a long test name that does not fit on the line with its callback', () => {\n  run()\n})\n",
    "xit('a long test name that does not fit on the line with its callback', () => {\n  run()\n})\n",
    "test.todo('a long test name that does not fit on the line with its callback', () => {\n  run()\n})\n",
    "describe.skip('a long test name that does not fit on the line with its callback', () => {\n  run()\n})\n",
    "test.fixme('a long test name that does not fit on the line with its callback', () => {\n  run()\n})\n",
    "it.fails('name', () => {\n  run()\n}, 2500)\n",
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

#[test]
fn only_prettiers_test_callees_keep_their_callback_on_the_call_line() {
    let prettier = prettier();
    let rasp = PathBuf::from(env!("CARGO_BIN_EXE_rasp"));
    for text in CASES {
        let expected = format_stdin(&prettier, &[], "case.test.ts", text);
        assert_eq!(
            expected.status.code(),
            Some(0),
            "prettier refused {text}: {}",
            String::from_utf8_lossy(&expected.stderr)
        );
        let actual = format_stdin(&rasp, &["fmt"], "case.test.ts", text);
        assert_eq!(
            actual.status.code(),
            Some(0),
            "rasp refused {text}: {}",
            String::from_utf8_lossy(&actual.stderr)
        );
        assert_eq!(
            String::from_utf8_lossy(&actual.stdout),
            String::from_utf8_lossy(&expected.stdout),
            "{text}"
        );
    }
}
