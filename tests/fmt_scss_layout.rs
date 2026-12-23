#![cfg(feature = "js")]

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const PAGES: &[&str] = &[
    "comments_beside_pairs.scss",
    "conditions.scss",
    "comments_beside_items.scss",
    "fonts_and_percentages.scss",
    "percentages_before_operators.scss",
    "interpolated_calls.scss",
    "interpolated_selectors.scss",
    "interpolated_strings_and_media.scss",
    "keyframe_names.css",
    "keyframe_names.less",
    "media_ranges.css",
    "media_ranges.scss",
    "module_configuration.scss",
    "module_members.scss",
    "named_arguments.scss",
    "slashes.css",
    "slashes_and_percentages.scss",
];

fn fixture(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/scss-layout")
        .join(name);
    std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()))
        .replace("\r\n", "\n")
}

fn piped(command: &mut Command, input: &str) -> String {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the formatter starts");
    let mut stdin = child.stdin.take().expect("stdin is piped");
    let input = input.to_owned();
    let writer = std::thread::spawn(move || stdin.write_all(input.as_bytes()));
    let output: Output = child.wait_with_output().expect("the formatter ends");
    writer
        .join()
        .expect("the writer ends")
        .expect("the formatter reads its input");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("the output is text")
}

fn rasp(name: &str, input: &str) -> String {
    let dir = tempfile::tempdir().expect("temporary directory");
    piped(
        Command::new(env!("CARGO_BIN_EXE_rasp"))
            .args(["fmt", "--stdin-filepath", name])
            .current_dir(dir.path()),
        input,
    )
}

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

#[test]
fn style_sheets_are_laid_out_as_expected() {
    for name in PAGES {
        let expected = fixture(&format!("expected/{name}"));
        assert_eq!(rasp(name, &fixture(name)), expected, "{name}");
        assert_eq!(rasp(name, &expected), expected, "{name} a second time");
    }
}

#[test]
fn line_endings_and_a_missing_last_line_do_not_change_the_layout() {
    for name in PAGES {
        let source = fixture(name);
        let expected = fixture(&format!("expected/{name}"));
        assert_eq!(rasp(name, source.trim_end()), expected, "{name}");
        assert_eq!(
            rasp(name, &source.replace('\n', "\r\n")),
            expected,
            "{name} with CRLF"
        );
    }
}

#[test]
fn the_expected_style_sheets_are_what_prettier_prints() {
    for name in PAGES {
        assert_eq!(
            piped(
                Command::new(prettier()).args(["--stdin-filepath", name]),
                &fixture(name)
            ),
            fixture(&format!("expected/{name}")),
            "{name}"
        );
    }
}

#[test]
fn a_subtracted_percentage_stays_a_subtraction() {
    assert_eq!(
        rasp(
            "a.scss",
            ".a {\n  b: (1 + 2)-50%;\n  c: f($a)-5%;\n  d: $a + 10%-5%;\n}\n"
        ),
        ".a {\n  b: (1 + 2)-50%;\n  c: f($a)-5%;\n  d: $a + 10%-5%;\n}\n"
    );
}

#[test]
fn a_comment_beside_an_interpolated_media_query_is_kept() {
    let source = "@media screen and #{$b}, /* c */ #{$c} {\n  a {\n    b: c;\n  }\n}\n";
    assert_eq!(rasp("a.scss", source), source);
}
