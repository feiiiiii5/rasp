#![cfg(feature = "js")]

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const WORDS: &str = "a {
  --a: one bg-$two-three py-.5;
  --a: $a;
  --a: a$b a-$b-c $a$b;
  --a: 1$a 1px$a 10%$a;
  --a: #fff$a $a#fff;
  --a: a#b #a#b a#fff #fff#fff 1px#FFF;
  --a: a $b $a #fff 1px #fff;
  --a: fn($a) fn(a$b, c-$d);
  color: one bg-$two-three;
  color: a$b a-$b-c $a$b 1$a 1px$a;
  color: a#b 1px#fff #fff $a;
}
";

const SCSS: &str = "a {
  --a: a#{$b}-$c;
  --a: 10%b 10% b;
  color: $a(1) $a (1);
  color: a&b;
  color: 10%b 10% b;
}
$x: a-$b-c $a$b;
";

const LESS: &str = "a {
  --a: a%b;
  color: $a(1) $a (1);
  color: a%b;
  color: a % b;
  color: 10%b 10% b;
}
";

const TIGHT: &str = "a {
  width: 100%#{ $x };
  color: 100%#{if($i,' !important','')};
  b: $a(1,2);
  b: 10px#{ $y }  2px;
}
";

const HASHES: &str = "a {
  color: #FFF$a;
  color: #FFF $a;
  color: #ABCDEF$b #FFF;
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
fn a_dollar_or_a_hash_inside_a_word_gets_no_space() {
    assert_matches_prettier("words.css", WORDS);
    assert_matches_prettier("words.scss", WORDS);
    assert_matches_prettier("words.less", WORDS);
}

#[test]
fn words_of_scss_and_less_stay_in_one_piece() {
    assert_matches_prettier("scss.scss", SCSS);
    assert_matches_prettier("less.less", LESS);
}

#[test]
fn an_interpolation_or_a_call_after_a_word_is_formatted() {
    assert_matches_prettier("tight.scss", TIGHT);
}

#[test]
fn a_hash_before_a_variable_keeps_its_capitals() {
    assert_matches_prettier("hashes.css", HASHES);
    assert_matches_prettier("hashes.scss", HASHES);
}

#[test]
fn formatting_again_changes_nothing() {
    let rasp = PathBuf::from(env!("CARGO_BIN_EXE_rasp"));
    for (name, text) in [
        ("words.css", WORDS),
        ("words.scss", WORDS),
        ("words.less", WORDS),
        ("scss.scss", SCSS),
        ("less.less", LESS),
        ("tight.scss", TIGHT),
        ("hashes.css", HASHES),
    ] {
        let once = format_stdin(&rasp, &["fmt"], name, text).stdout;
        let once = String::from_utf8_lossy(&once);
        let twice = format_stdin(&rasp, &["fmt"], name, &once).stdout;
        assert_eq!(String::from_utf8_lossy(&twice), once);
    }
}
