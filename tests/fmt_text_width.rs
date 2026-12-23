#![cfg(feature = "js")]

use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const CELLS: &[&str] = &[
    "\u{644}\u{627}",
    "\u{644}\u{625}\u{644}\u{623}\u{644}\u{622}",
    "\u{627}\u{644}\u{639}\u{62f}\u{62f} \u{627}\u{644}\u{625}\u{62c}\u{645}\u{627}\u{644}\u{64a}",
    "\u{915}\u{94d}\u{937}\u{947}\u{924}\u{94d}\u{930}",
    "\u{e01}\u{e47}",
    "e\u{301}",
    "\u{d55c}\u{ae00} \u{4e2d}\u{6587}",
    "\u{ff71}\u{ff72}\u{ff73} \u{ff21}",
    "a\u{200b}b\u{200d}c\u{ad}d",
    "\u{a9} \u{a9}\u{fe0f} \u{2764} \u{2764}\u{fe0f}",
    "1\u{fe0f}\u{20e3} 1\u{20e3} 12",
    "\u{1f44d} \u{1f44d}\u{1f3fd} \u{1f5d1} \u{1f5d1}\u{fe0f}",
    "\u{1f469}\u{200d}\u{1f4bb} \u{2764}\u{fe0f}\u{200d}\u{1f525}",
    "\u{1f1fa}\u{1f1f8} \u{1f1fa}",
    "\u{1f3f4}\u{e0067}\u{e0062}\u{e0065}\u{e006e}\u{e0067}\u{e007f}",
    "a\u{fe0f} \u{2460}",
    "\u{261d} \u{270c}\u{1f3fd} \u{1f590}",
    "a\u{1f3fd}\u{1f3fd}",
];

const ARABIC_KEYS: &str = "export default {\n  stats: {\n    vectors: {\n      description: \"\u{627}\u{644}\u{639}\u{62f}\u{62f} \u{627}\u{644}\u{625}\u{62c}\u{645}\u{627}\u{644}\u{64a} \u{644}\u{644}\u{645}\u{62a}\u{62c}\u{647}\u{627}\u{62a} \u{641}\u{64a} \u{642}\u{627}\u{639}\u{62f}\u{629} \u{628}\u{64a}\u{627}\u{646}\u{627}\u{62a} \u{627}\u{644}\u{645}\u{62a}\u{62c}\u{647}\u{627}\u{62a} \u{627}\u{644}\u{62e}\u{627}\u{635}\u{629} \u{628}\u{643}.\",\n    },\n  },\n};\n";

const AFTER_A_TEMPLATE: &str = "const a = `\n\u{644}\u{627}\u{644}\u{627}\u{644}\u{627}\u{644}\u{627} \u{2764}\u{fe0f}`.concat(firstArgument, secondArgument, thirdArgument);\n";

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

fn formatted(program: &Path, prefix: &[&str], name: &str, text: &str) -> String {
    let output = format_stdin(program, prefix, name, text);
    assert_eq!(
        output.status.code(),
        Some(0),
        "{} refused {text:?}: {}",
        program.display(),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap_or_else(|error| panic!("{error}"))
}

fn assert_matches_prettier(name: &str, text: &str) {
    let rasp = PathBuf::from(env!("CARGO_BIN_EXE_rasp"));
    let once = formatted(&rasp, &["fmt"], name, text);
    assert_eq!(once, formatted(&prettier(), &[], name, text), "{text:?}");
    assert_eq!(
        formatted(&rasp, &["fmt"], name, &once),
        once,
        "second pass: {text:?}"
    );
}

#[test]
fn table_cells_are_as_wide_as_prettier_measures_them() {
    for cell in CELLS {
        let mut table =
            String::from("| a | b |\n| --- | --- |\n| 0123456789012345678901234567 | y |\n");
        writeln!(table, "| {cell} | x |").unwrap_or_else(|error| panic!("{error}"));
        assert_matches_prettier("table.md", &table);
    }
}

#[test]
fn long_strings_break_where_prettier_breaks_them() {
    assert_matches_prettier("ar.js", ARABIC_KEYS);
    assert_matches_prettier("template.js", AFTER_A_TEMPLATE);
}
