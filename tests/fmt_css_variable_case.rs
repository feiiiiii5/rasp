#![cfg(feature = "js")]

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const SOURCE: &str = r#"@headerBackground: #2d6fc7;
@headerColor:#f7f2c7;
@bodyFont:"Open Sans";
@bodySize:  1.5em  2px;
@mixinSet: {
  color: red;
}
@Media print {
  a {
    b: c;
  }
}
@Page :first {
  a: b;
}
@Page:first {
  a: b;
}

a {
  @localWidth: 1px;
  width: @localWidth;
  @mixinSet();
}
"#;

const GLUED: &str =
    "@mainColor:red;\n@AltColor : blue;\na {\n  color: @mainColor;\n  background: @AltColor;\n}\n";

const COLONS: &str = "@Nest :hover {}
@Custom-Selector :--h h1;
@Extend :hover;
";

const NAMES_AT_THE_END: &[&str] = &[
    "@foo",
    "@tailwind",
    "@content",
    "@layer",
    "@Foo",
    "a{b:c}@d",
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
fn a_variable_of_another_language_in_a_css_file_keeps_its_name() {
    assert_matches_prettier("input.css", SOURCE);
}

#[test]
fn a_selector_after_the_name_makes_no_variable() {
    assert_matches_prettier("input.css", COLONS);
}

#[test]
fn a_file_may_end_after_an_at_rule_name() {
    for source in NAMES_AT_THE_END {
        assert_matches_prettier("input.css", source);
    }
    assert_matches_prettier("input.md", "```css\n@tailwind\n```\n");
}

#[test]
fn a_variable_glued_to_its_value_keeps_its_name() {
    let output = format_stdin(
        &PathBuf::from(env!("CARGO_BIN_EXE_rasp")),
        &["fmt"],
        "input.css",
        GLUED,
    );
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&output.stdout), GLUED);
}
