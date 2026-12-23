#![cfg(feature = "js")]

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const MODULE: &[&str] = &[
    "const m = await /re/g.exec(x);\n",
    "await (\n  // c\n  foo\n);\n",
    "await (a)\n",
    "await [a]\n",
    "await +a\n",
    "await `x`\n",
    "await (async () => {\n  x\n})\n",
    "await (async () => {\n  x\n})();\n",
    "await (aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa || bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb);\n",
    "await a;\nawait (b);\n",
    "async function f() {\n  await (b);\n}\n",
];

const SCRIPT: &[(&str, &str)] = &[
    (
        "var await = 1;\nawait (x);\n",
        "var await = 1;\nawait(x);\n",
    ),
    (
        "function await() {}\nawait (b);\n",
        "function await() {}\nawait(b);\n",
    ),
    (
        "function f() {\n  await (b);\n}\n",
        "function f() {\n  await(b);\n}\n",
    ),
    ("with (a) {\n  b;\n}\n", "with (a) {\n  b;\n}\n"),
    (
        "with (a) {\n  b;\n}\nasync () => await (c);\n",
        "with (a) {\n  b;\n}\nasync () => await c;\n",
    ),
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

fn format_stdin(program: &Path, prefix: &[&str], name: &str, text: &str) -> String {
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
    let Output {
        status,
        stdout,
        stderr,
    } = child
        .wait_with_output()
        .unwrap_or_else(|error| panic!("{error}"));
    assert!(
        status.success(),
        "{} on {name}: {}",
        program.display(),
        String::from_utf8_lossy(&stderr)
    );
    String::from_utf8(stdout).unwrap_or_else(|error| panic!("{error}"))
}

fn rasp(name: &str, text: &str) -> String {
    format_stdin(Path::new(env!("CARGO_BIN_EXE_rasp")), &["fmt"], name, text)
}

#[test]
fn await_in_a_file_without_imports_is_the_operator() {
    let prettier = prettier();
    for source in MODULE {
        for name in ["a.js", "a.ts", "a.tsx"] {
            let once = rasp(name, source);
            assert_eq!(
                once,
                format_stdin(&prettier, &[], name, source),
                "{name}: {source}"
            );
            assert_eq!(rasp(name, &once), once, "{name} changed on a second pass");
        }
    }
}

#[test]
fn await_in_embedded_code_is_the_operator() {
    let prettier = prettier();
    for (name, source) in [
        (
            "a.md",
            "# T\n\n```js\nconst m = await /re/g.exec(x);\nawait (a);\n```\n",
        ),
        ("a.vue", "<script setup>\nawait (a)\n</script>\n"),
        ("a.html", "<script type=\"module\">\nawait (a)\n</script>\n"),
    ] {
        assert_eq!(
            rasp(name, source),
            format_stdin(&prettier, &[], name, source),
            "{name}"
        );
    }
}

#[test]
fn a_file_that_is_no_module_keeps_await_as_a_name() {
    for (source, expected) in SCRIPT {
        assert_eq!(rasp("a.js", source), *expected);
    }
}
