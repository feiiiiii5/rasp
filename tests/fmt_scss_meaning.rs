#![cfg(feature = "js")]

#[path = "support/prettier.rs"]
mod prettier;

use prettier::{assert_matches_prettier, format_stdin};

const LIKE_PRETTIER: &str = "$m: ($b-#{$c}%/f(d /* x */), 1);
$a: $a-$b/f(d /* x */);
$p: (a: $a%, );
$q: (a: $a-10%, b: 1);
$z: max(-$n, 1px);
a { margin: 0 max(1px, -$gutter * 2) clamp(-$n, 1px, 2px); }
$c: (
  /* a
  b */
  k: 1,
);
@each $k, $v in (a: 1, -$b: (c: d)) { e: f }
@include x((a: 1, -$b: (c: d)));
@include x((-1: 1,));
@include x((
  // c
  -1: 1,
));
a { grid-template: [start] 1fr [end]/auto; }
";

const ESCAPES: &str = r"a {
  b: a\31  b;
  c: 12px \5b8b  \4f53;
  d: f(a\31  $b);
  e: [a\31  b];
  f: a\31  -1;
  g: a\31  + b;
  h: \31 / 2;
}
@if $a == a\31 {
  b: c;
}
";

const LINE_COMMENT: &str = "a {
  --x: #{// c
 $x};
}
";

const OPERATION_IN_A_MAP: &str = "@include m(
  $a,
  $map: (
    width: ($a * 2),
    color: red
  ),
  $z: 1
);
";

fn assert_formats_to(name: &str, text: &str, expected: &str) {
    let rasp = std::path::Path::new(env!("CARGO_BIN_EXE_rasp"));
    for source in [text, expected] {
        let output = format_stdin(rasp, &["fmt"], name, source);
        assert_eq!(String::from_utf8_lossy(&output.stdout), expected);
    }
}

#[test]
fn maps_masks_and_math_functions_match_prettier() {
    assert_matches_prettier("input.scss", LIKE_PRETTIER);
}

#[test]
fn the_space_after_an_escape_separates_two_values() {
    assert_formats_to("input.scss", ESCAPES, ESCAPES);
    assert_formats_to(
        "input.css",
        "a { b: a\\31  b; }",
        "a {\n  b: a\\31  b;\n}\n",
    );
}

#[test]
fn a_line_comment_in_an_interpolation_swallows_no_code() {
    assert_formats_to("input.scss", LINE_COMMENT, LINE_COMMENT);
}

#[test]
fn an_operation_in_a_map_argument_keeps_the_map_open() {
    assert_formats_to("input.scss", OPERATION_IN_A_MAP, OPERATION_IN_A_MAP);
}
