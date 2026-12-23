#![cfg(feature = "js")]

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const SOURCE: &str = "@keyframes a {
  @for $i from 0 through 10 {
    #{$i * 10}% {
      left: #{$i}% #{$i}%;
    }
  }
}

@keyframes b {
  0%,
  #{$i}%,
  #{$j}.5% {
    left: 0;
  }

  #{$k}0% {
    left: 1px;
  }
}

@keyframes c { #{$i}% { left: 0; } #{$i + 1}%, 50% { left: 1px; } a#{$i}#{$j}% { left: #{$i}%; } }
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
fn keyframes_with_interpolated_percentages() {
    assert_matches_prettier("input.scss", SOURCE);
}

#[test]
fn keyframes_below_a_comment_with_a_colon() {
    let source = "@keyframes x {\n  // step: first\n  #{$i}% {\n    left: 0;\n  }\n}\n";
    assert_matches_prettier("input.scss", source);
}

#[test]
fn two_line_comments_before_a_flag_stay_apart() {
    let rasp = PathBuf::from(env!("CARGO_BIN_EXE_rasp"));
    let source = "$a: 1 // one\n// two\n!default;\n";
    let output = format_stdin(&rasp, &["fmt"], "input.scss", source);
    let text = String::from_utf8_lossy(&output.stdout);
    assert_eq!(output.status.code(), Some(0), "{text}");
    assert!(
        !text
            .lines()
            .any(|line| line.contains("one") && line.contains("two")),
        "{text}"
    );
    assert!(text.contains("!default;"), "{text}");
}
