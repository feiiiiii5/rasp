#![cfg(feature = "js")]

#[path = "support/prettier.rs"]
mod prettier;

use prettier::assert_matches_prettier;

const ARGS: &str = r#".a {
  width: fn((one: 1));
  width: fn($one: (two: 2));
  width: fn(1, $one: (two: 2));
  width: fn(("n" + $k: 1));
  width: fn((#{$k}: 1));
  width: fn((-$k: 1));
  width: fn(($k/2: 1));
  width: fn((one: (1, 2) + 3));
  width: fn(("n" + $k: (1, 2), one: (two: 2)));
  @include a(1, $one: (two: 2));
  @include a($one: (two: 2));
  @include a((-1: (1, 2)));
}
"#;

const OTHER: &str = r##"@mixin a($one: (two: 2), $three: (1, 2)) {
  width: 1;
}

@mixin b($one, $three: (1, 2), $four: (one: 1)) {
  width: 1;
}

@function c($key, $value) {
  $map: map.merge($map, ("n" + $key: (-$value)));
  $map: map.merge($map, (#{$key}: $value));
  $map: map.merge($map, ($key: $value));
  $map: map.merge($map, ("#{$key}-n": $value));
  @return map.merge($map, ("n" + $key: $value));
}

@function d() {
  @return (one: (1, 2), two: (three: 3), four: 4);
}

@function e() {
  @return (one: 1, two: 2);
}
"##;

const DECLARATIONS: &str = r#"$a: ("n" + $k: (1, 2));
$a: (one: (1, 2), two: (three: 3));
$a: ("n" + $k: 1, one: (two: 2));
$a: (one two: 1);
"#;

#[test]
fn a_map_argument_breaks_only_when_its_first_key_is_one_part() {
    assert_matches_prettier("args.scss", ARGS);
}

#[test]
fn nested_maps_break_in_parameters_and_at_rules() {
    assert_matches_prettier("other.scss", OTHER);
}

#[test]
fn a_variable_with_a_computed_first_key_stays_on_one_line() {
    assert_matches_prettier("declarations.scss", DECLARATIONS);
}
