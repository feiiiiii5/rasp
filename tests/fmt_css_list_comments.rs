#![cfg(feature = "js")]

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const FONT_FACE: &str = "@font-face {
  src: local(''),
       url(a.woff2) format('woff2'), /* new */
       url(a.woff) format('woff'); /* old */
}
";

const LONG_FONT_FACE: &str = "@font-face {
  font-family: 'Inter var';
  src: local(''),
       url('../fonts/inter-v3-latin-regular-long-name.woff2') format('woff2'), /* Chrome 26+, Opera 23+, Firefox 39+ */
       url('../fonts/inter-v3-latin-regular-long-name.woff') format('woff'); /* Chrome 6+, Firefox 3.6+, IE 9+, Safari 5.1+ */
}
";

const LISTS: &str = "a {
  transition: opacity 1s ease, /* c */ /* d */
    transform 1s ease, /* e */
  /* f */
   color 2s;
}
a {
  transition: opacity 1s ease,
    /* c */ transform 1s ease;
}
a {
  transition: opacity 1s ease, /* c
  d */
    transform 1s ease;
}
a {
  font-family: Aaaaaaaaaaaaaaaaaaaaaaaa, /* c */
    Bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb, Cccccccccccccccccccccccc, Dddddddddd;
}
a {
  background: url('a.png') no-repeat, /* ccccccccccccccccccccccc */
   url('bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb.png') no-repeat center center / cover aaaa;
}
a {
  background: url('a.png') no-repeat, /* cccccccccccccccc cccccc cccccccc ccccccccccccccc cccccccccccccccccccccc ccccc */
   red;
}
a {
 transition: opacity 1s, /* aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa */
 /* bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb */
 /* c */
 color 2s;
}
";

const IN_AT_RULE: &str = "@media print {
 a {
background: url('a.png') no-repeat, /* ccccccccccccccccccccccc cc */
   url('bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb.png') no-repeat center center,
 /* ddddddddddddddddddddddddddddddddddddddd */
 linear-gradient(to right, rgba(255, 255, 255, 0.1111) 0%, rgba(255, 255, 255, 0.222) 100%, blue), /* e */ linear-gradient(to right, rgba(255, 255, 255, 0.1111) 0%, rgba(255, 255, 255, 0.222) 100%, blue);
 transition: opacity 1s, /* c */
 color 2s;
 font-family: A, /* ccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc */
 Bbbbbbbbbbbbbbb, C;
}
}
@font-face {
 src: a b, /* c */
 linear-gradient(to right, rgba(255, 255, 255, 0.1111) 0%, rgba(255, 255, 255, 0.222) 100%, blue), /* ccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc */
 linear-gradient(to right, rgba(255, 255, 255, 0.1111) 0%, rgba(255, 255, 255, 0.222) 100%, blue), /* ccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc */
 url(a.png);
}
";

const ARGUMENTS: &str = "a {
 x: foo(a, /* c */
 b, c d);
 y: foo(a,
 /* c */
 b);
}
a {
  background: linear-gradient(to right, red 0%, /* c */
   blue 100%), /* d */
   url(a.png);
}
";

const CUSTOM_PROPERTIES: &str = "a {
 --w: a, /* c */
 c, /* d */ e;
 --x: a b, /* c */
 c;
--y: a b,
 c d;
 font: a b, /* c */
 c;
font-family: a b, /* c */
 c d;
}
";

const SCSS: &str = "a {
 @include foo {
background: url('a.png') no-repeat, /* ccccccccccccccccccccccc cc */
   url('bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb.png') no-repeat center center,
 /* ddddddddddddddddddddddddddddddddddddddd */
 linear-gradient(to right, rgba(255, 255, 255, 0.1111) 0%, rgba(255, 255, 255, 0.222) 100%, blue), /* e */ linear-gradient(to right, rgba(255, 255, 255, 0.1111) 0%, rgba(255, 255, 255, 0.222) 100%, blue);
 transition: opacity 1s, /* c */
 color 2s;
 font-family: A, /* ccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc */
 Bbbbbbbbbbbbbbb, C;
}
}
@mixin foo($a) {
background: url('a.png') no-repeat, /* ccccccccccccccccccccccc cc */
   url('bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb.png') no-repeat center center,
 /* ddddddddddddddddddddddddddddddddddddddd */
 linear-gradient(to right, rgba(255, 255, 255, 0.1111) 0%, rgba(255, 255, 255, 0.222) 100%, blue), /* e */ linear-gradient(to right, rgba(255, 255, 255, 0.1111) 0%, rgba(255, 255, 255, 0.222) 100%, blue);
 transition: opacity 1s, /* c */
 color 2s;
 font-family: A, /* ccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc */
 Bbbbbbbbbbbbbbb, C;
}
a {
 b {
 c {
background: url('a.png') no-repeat, /* ccccccccccccccccccccccc cc */
   url('bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb.png') no-repeat center center,
 /* ddddddddddddddddddddddddddddddddddddddd */
 linear-gradient(to right, rgba(255, 255, 255, 0.1111) 0%, rgba(255, 255, 255, 0.222) 100%, blue), /* e */ linear-gradient(to right, rgba(255, 255, 255, 0.1111) 0%, rgba(255, 255, 255, 0.222) 100%, blue);
 transition: opacity 1s, /* c */
 color 2s;
 font-family: A, /* ccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc */
 Bbbbbbbbbbbbbbb, C;
}
}
}
a {
 transition: opacity 1s, // c
 /* d */
 color 2s,
 /* e */ // f
 width 3s, // g
 // h
 /* i */ height 2s;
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
fn a_short_value_stays_on_the_line_of_its_comment() {
    assert_matches_prettier("font.css", FONT_FACE);
}

#[test]
fn a_long_value_after_a_comment_is_indented_in_an_at_rule() {
    assert_matches_prettier("font.css", LONG_FONT_FACE);
    assert_matches_prettier("media.css", IN_AT_RULE);
}

#[test]
fn comments_lead_the_next_value_in_every_syntax() {
    for name in ["lists.css", "lists.scss", "lists.less"] {
        assert_matches_prettier(name, LISTS);
    }
}

#[test]
fn comments_between_arguments_lead_the_next_argument() {
    for name in ["arguments.css", "arguments.scss", "arguments.less"] {
        assert_matches_prettier(name, ARGUMENTS);
    }
}

#[test]
fn comments_in_a_custom_property_do_not_break_its_list() {
    assert_matches_prettier("custom.css", CUSTOM_PROPERTIES);
}

#[test]
fn comments_follow_the_enclosing_scss_rule() {
    assert_matches_prettier("rules.scss", SCSS);
}

#[test]
fn formatting_again_changes_nothing() {
    let rasp = PathBuf::from(env!("CARGO_BIN_EXE_rasp"));
    for (name, text) in [
        ("font.css", FONT_FACE),
        ("font.css", LONG_FONT_FACE),
        ("lists.css", LISTS),
        ("media.css", IN_AT_RULE),
        ("arguments.css", ARGUMENTS),
        ("custom.css", CUSTOM_PROPERTIES),
        ("rules.scss", SCSS),
    ] {
        let once = format_stdin(&rasp, &["fmt"], name, text).stdout;
        let once = String::from_utf8_lossy(&once);
        let twice = format_stdin(&rasp, &["fmt"], name, &once).stdout;
        assert_eq!(String::from_utf8_lossy(&twice), once);
    }
}
