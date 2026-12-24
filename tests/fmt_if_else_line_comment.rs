#![cfg(feature = "js")]

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const SOURCES: &[&str] = &[
    "if (a)\n  b();\nelse // c\n  d();\n",
    "if (a) b();\nelse // c\n  d();\n",
    "if (a) {\n  if (b)\n    c();\n  else // worker\n    process.send({init: 1});\n}\n",
    "if (a) b(); // c\nelse d();\n",
    "if (a) b(); // c\nelse // e\n  d();\n",
    "if (a) { b(); } else // c\n  d();\n",
    "if (a) b();\nelse /* c */ d();\n",
    "if (a) b();\nelse if (c) // e\n  d();\nelse f();\n",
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

fn assert_matches_prettier(name: &str, text: &str) -> String {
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
    let actual = String::from_utf8_lossy(&actual.stdout).into_owned();
    assert_eq!(actual, String::from_utf8_lossy(&expected.stdout));
    actual
}

#[test]
fn a_line_comment_after_else_leaves_the_consequent_alone() {
    for (index, source) in SOURCES.iter().enumerate() {
        let name = format!("case{index}.js");
        let once = assert_matches_prettier(&name, source);
        assert_eq!(
            assert_matches_prettier(&name, &once),
            once,
            "{name} changed on a second pass"
        );
    }
}
