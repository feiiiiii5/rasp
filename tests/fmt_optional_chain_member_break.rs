#![cfg(feature = "js")]

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const CHAINS: &str = "class A {
  m() {
    this._position = this._editor._getViewModel()?.getPrimaryCursorState().modelState.position;
    this._position = this._editor._getViewModel().getPrimaryCursorState().modelState.position111;
    posit = this._editor._getViewModel()?.getPrimaryCursorState().modelState.position1111111111111;
    this._position = this._editor._getViewModel()?.getPrimaryCursorState().modelState111111111111;
    this._position = this._editor.model?.getPrimaryCursorState.modelState.position22222222222222;
    this._position = this._editor.model()?.getPrimaryCursorState.modelState.position2222222222222;
    this._position = editor?.getPrimaryCursorState.modelState.position2222222222222.selectionStart;
    this._position = editor?.getPrimaryCursorState.modelState(position2222222222222.selectionSt).foo;
    this._position = editor?.getPrimaryCursorState.modelState(position2222222222222.selection).foo.bar;
    this._position = (this._editor._getViewModel()?.getPrimaryCursorState().modelState).position222;
    this._position = this._editor[_getViewModel]?.getPrimaryCursorState[11111].modelState.position22222;
    new (this._editor._getViewModel()?.getPrimaryCursorState().modelState.position.selections.first)();
    use(this._editor._getViewModel()?.getPrimaryCursorState().modelState.position, selections.first);
  }
}
const p = this._editor._getViewModel()?.getPrimaryCursorState().modelState.position1111111111;
const q = this._editor._getViewModel().getPrimaryCursorState().modelState.position11111111111;
";

const NON_NULL: &str = "class A {
  m() {
    this._position = this._editor._getViewModel()?.getPrimaryCursorState().modelState.position!;
    this._position = this._editor._getViewModel()?.getPrimaryCursorState()!.modelState.position!.foo;
    this._position = this._editor._getViewModel()!.getPrimaryCursorState()!.modelState.position!.foo;
  }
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
fn members_after_an_optional_chain_break_as_in_prettiers_typescript_parser() {
    assert_matches_prettier("chains.ts", CHAINS);
    assert_matches_prettier("chains.tsx", CHAINS);
    assert_matches_prettier("non_null.ts", NON_NULL);
}

#[test]
fn members_after_an_optional_chain_stay_together_as_in_prettiers_babel_parser() {
    assert_matches_prettier("chains.js", CHAINS);
    assert_matches_prettier("chains.mjs", CHAINS);
}
