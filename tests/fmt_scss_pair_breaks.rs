#![cfg(feature = "js")]

#[path = "support/prettier.rs"]
mod prettier;

use prettier::assert_matches_prettier;

const MAPS: &str = r#"$tokens: (
  one: fn("a long argument here", "another long argument here", $and-one-more-of-them),
  two: one-long-word another-long-word a-third-long-word a-fourth-long-word a-fifth-long-word,
  three: math.div($first-long-name-of-a-variable, 2) + math.div($second-long-name-of-it, 2),
  four: "a string that is so long that it does not fit on the line at all, not even on its own line",
  a-key-that-is-already-quite-long-on-its-own-line: $a-variable-with-a-name-that-is-long,
  five: #{fn("a long argument here", "another long argument here", $and-one-more-of-them)},
  // a note
  six: 6,
  seven: (one: fn("a long argument here", "another long argument here", $and-one-more), two: 2),
);
"#;

const ARGUMENTS: &str = r#".a {
  @include make($first: fn("a long argument here", "another long argument here", $more-of-them));
  width: make($first: one-long-word another-long-word a-third-long-word a-fourth-long-word, $b: 1);
}

@function make($first: fn("a long argument here", "another long argument here", $more-of-them), $b: 1) {
  @return $first;
}

@mixin other(
  // a note
  $first-parameter-with-a-long-name-of-its-own: $a-default-with-a-name-that-is-also-long,
  $second: 2,
  $third
) {
  width: $first;
}
"#;

const CONFIG: &str = r#"@use "a" with (
  $b: fn("a long argument here", "another long argument here", $and-one-more-of-them),
  $a-variable-with-a-name-that-is-already-long: $another-variable-with-a-name-that-is-long,
  $d: one-long-word another-long-word a-third-long-word a-fourth-long-word a-fifth-long-word,
  $a: (b: 1),
  $e: 1
);
"#;

#[test]
fn a_map_value_breaks_after_the_colon_only_when_its_start_does_not_fit() {
    assert_matches_prettier("maps.scss", MAPS);
}

#[test]
fn named_arguments_and_defaults_break_like_map_values() {
    assert_matches_prettier("arguments.scss", ARGUMENTS);
}

#[test]
fn module_settings_break_like_map_values() {
    assert_matches_prettier("config.scss", CONFIG);
}
