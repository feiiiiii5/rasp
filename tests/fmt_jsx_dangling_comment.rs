#![cfg(feature = "js")]

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const CASES: &[(&str, &str)] = &[
    (
        "object.tsx",
        "const a = <Link to={to} activeOptions={{\n  // only a comment\n}} />\n",
    ),
    ("array.tsx", "const a = <A x={[\n  // c\n]} />\n"),
    ("call.tsx", "const a = <A x={f(\n  // c\n)} />\n"),
    ("generic-call.tsx", "const a = <A x={f<T>(\n  // c\n)} />\n"),
    ("arrow.tsx", "const a = <A x={(\n  // c\n) => 1} />\n"),
    ("child.tsx", "const a = <A>{{\n  // c\n}}</A>\n"),
    ("optional-call.tsx", "const a = <A x={f?.(\n  // c\n)} />\n"),
    ("optional-call.jsx", "const a = <A x={f?.(\n  // c\n)} />\n"),
    ("object.jsx", "const a = <A x={{\n  // c\n}} />\n"),
    (
        "block-comment.tsx",
        "const a = <A x={{ /* c */ }} y={[/* c */]} z={f(/* c */)} />\n",
    ),
    ("filled-array.tsx", "const a = <A x={[1,\n  // c\n]} />\n"),
    (
        "filled-object.tsx",
        "const a = <A x={{ a: 1,\n  // c\n}} />\n",
    ),
    (
        "body-comment.tsx",
        "const a = <A x={() => {\n  // c\n}} y={function () {\n  // c\n}} />\n",
    ),
    (
        "callback-comment.tsx",
        "const a = <A x={f(() => {\n  // c\n})} />\n",
    ),
    ("member.tsx", "const a = <A x={{\n  // c\n}.a} />\n"),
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
fn jsx_containers_around_expressions_holding_comments_match_prettier() {
    let prettier = prettier();
    let rasp = PathBuf::from(env!("CARGO_BIN_EXE_rasp"));
    for (name, text) in CASES {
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
            String::from_utf8_lossy(&expected.stdout),
            "{name}"
        );
    }
}
