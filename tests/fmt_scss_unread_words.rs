#![cfg(feature = "js")]

#[path = "support/prettier.rs"]
mod prettier;

use prettier::assert_matches_prettier;

const SCSS: &str = r#"@mixin rtl($where: true) {
  $sel: ":is";
  @at-root #{$sel}(.#{$prefix}m-rtl, [dir="rtl"]) #{&} { @content; }
}
#{$sel}(.b,   .C>a):hover, .B>c { b: c; }
é#{$sel}(.é) { b: c; }
a {
  &#{$sel}(.b) , > b { b: c; }
  font: 1px { family: b; }
}
@include keyframes(bounce) {
  from,20%, 45.50%  , to { b: c; }
  30% { b: linear-gradient(red, 20%); }
}
"#;

const LESS: &str = "@keyframes a {
  @{p}% { b: c; }
  0%, @{q}% { b: c; }
}
.t() {
  @{p}% { b: @c[400]; }
}
";

const QUERIES: &str = r#"@media ~"@{p}" { a { b: c; } }
@media ~"screen and @{p}" and (min-width: 1px) { a { b: ~'c'; } }
@media screen and ~"é" { a { b: c; } }
@media ~'@{p}', print { a { b: c; } }
@container ~"@{p}" { a { b: c; } }
.a { @media ~"@{p}" { b: c; } }
@keyframes ~'@{p}-a' { 0% { b: c; } }
@keyframes 'a' { 0% { b: c; } }
"#;

const LOOKUPS: &str = ".t() {
  primary: .set-orange()[400];
  secondary: .set-black()[default];
}
";

#[test]
fn a_call_with_an_interpolated_name_is_read_in_a_selector() {
    assert_matches_prettier("input.scss", SCSS);
}

#[test]
fn an_interpolated_keyframe_and_a_numbered_lookup_are_read_in_less() {
    assert_matches_prettier("input.less", LESS);
}

#[test]
fn an_escaped_string_is_read_as_a_less_media_query() {
    assert_matches_prettier("input.less", QUERIES);
}

fn rasp_fmt(name: &str, source: &str) -> (bool, String) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".git")).unwrap();
    let file = dir.path().join(name);
    std::fs::write(&file, source).unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_rasp"))
        .arg("fmt")
        .current_dir(dir.path())
        .output()
        .unwrap();
    (
        output.status.success(),
        std::fs::read_to_string(&file).unwrap(),
    )
}

#[test]
fn a_numbered_lookup_stays_next_to_its_mixin() {
    assert_eq!(rasp_fmt("input.less", LOOKUPS), (true, LOOKUPS.to_owned()));
}

#[test]
fn a_file_that_stays_unread_is_refused_and_kept() {
    let source = "#{$a}(.b) { b: c; }\nd { e: ; } }\n";
    assert_eq!(rasp_fmt("input.scss", source), (false, source.to_owned()));
}
