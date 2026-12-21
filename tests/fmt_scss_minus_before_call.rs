#![cfg(feature = "js")]

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const SCSS: &str = ".a {
  width: math.div($gutter-wide-and-long, 2) - math.div($gutter-condensed-long, 2);
  width: $gutter-wide-and-very-long-variable-name - math.div($gutter-condensed, 2);
  width: $gutter-wide-and-very-long-variable-name - $gutter-condensed-long-name;
  width: $gutter-wide-and-very-long-variable-name + math.div($gutter-condensed, 2);
  height: calc(100% - var(--tearsheet-vertical-gap-long, calc(#{$spacing-11} + #{$spacing-03})));
  padding: calc((size('height') - var(--temp-expressive-line-height-long)) / 2 - to-rem(1px));
  margin: calc(density('padding-inline-long') * 3 + to-rem(16px) - to-rem(1px)) 0 0 0;
}
";

const LESS: &str = ".a {
  width: percentage(@gutter-wide-and-long, 2) - percentage(@gutter-condensed-long, 2);
  width: @gutter-wide-and-very-long-variable-name - percentage(@gutter-condensed, 2);
  width: @gutter-wide-and-very-long-variable-name - @gutter-condensed-long-name;
  width: @gutter-wide-and-very-long-variable-name + percentage(@gutter-condensed, 2);
  height: calc(100% - var(--tearsheet-vertical-gap-long, calc(@s11 + @s03)));
  padding: calc((size('height') - var(--temp-expressive-line-height-long)) / 2 - to-rem(1px));
  margin: calc(density('padding-inline-long') * 3 + to-rem(16px) - to-rem(1px)) 0 0 0;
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
fn scss_minus_before_a_call_keeps_the_call_on_its_line() {
    assert_matches_prettier("hug.scss", SCSS);
}

#[test]
fn less_minus_before_a_call_still_breaks_after_the_minus() {
    assert_matches_prettier("hug.less", LESS);
}
