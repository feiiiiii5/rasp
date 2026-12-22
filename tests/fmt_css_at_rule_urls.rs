#![cfg(feature = "js")]

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const SOURCE: &str = "@a url(http://example.org);

@a b url(http://example.org) c url( //example.org/d ) e;

@a url(http://example.org)
{
  b: c;
}

.d {
  @e url(//example.org) f;
  background: url(http://example.org) no-repeat;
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
fn urls_in_unknown_at_rules_are_no_comments() {
    assert_matches_prettier("input.scss", SOURCE);
}

#[test]
fn urls_in_unknown_less_at_rules_are_no_comments() {
    assert_matches_prettier(
        "input.less",
        "@a url(http://example.org);\n\n@b url(http://example.org)\n{\n  c: d;\n}\n",
    );
}

#[test]
fn a_long_url_takes_no_longer_per_byte() {
    let seconds = |slashes: usize| {
        let source = format!("a {{\n  b: url(data:x,{});\n}}\n", "//".repeat(slashes));
        let started = std::time::Instant::now();
        let rasp = PathBuf::from(env!("CARGO_BIN_EXE_rasp"));
        let output = format_stdin(&rasp, &["fmt"], "input.css", &source);
        assert_eq!(output.stdout, source.as_bytes());
        started.elapsed().as_secs_f64()
    };
    let short = seconds(50_000).max(0.2);
    let long = seconds(500_000);
    assert!(long < short * 30.0, "{short} s, then {long} s");
}

#[test]
fn an_interpolated_url_in_an_unknown_at_rule_stays_whole() {
    let source = "@a URL(http://example.org/#{$b});\n";
    let rasp = PathBuf::from(env!("CARGO_BIN_EXE_rasp"));
    let output = format_stdin(&rasp, &["fmt"], "input.scss", source);
    assert_eq!(String::from_utf8_lossy(&output.stdout), source);
}

fn formatted(name: &str, source: &str) -> String {
    let rasp = PathBuf::from(env!("CARGO_BIN_EXE_rasp"));
    let output = format_stdin(&rasp, &["fmt"], name, source);
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn a_comment_in_a_function_that_only_ends_in_url_stays_a_comment() {
    for name in ["my-url", "myurl", "my_url", "\u{e9}url"] {
        let text = formatted("input.scss", &format!("$x: {name}(//todo\n);\n"));
        let comment = text.lines().find(|line| line.contains("//todo"));
        assert!(
            comment.is_some_and(|line| line.ends_with("//todo")),
            "{text}"
        );
    }
}

#[test]
fn a_commented_url_over_two_lines_stays_a_comment() {
    let source = "// src: url(\n//  );\na {\n  b: c;\n}\n";
    for name in ["input.scss", "input.less"] {
        assert_eq!(formatted(name, source), source);
    }
}
