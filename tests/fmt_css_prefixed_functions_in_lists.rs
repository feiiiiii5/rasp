#![cfg(feature = "js")]

#[path = "support/prettier.rs"]
mod prettier;

use prettier::assert_matches_prettier;

const SOURCE: &str = "a {
  b: a, --moz-linear-gradient(45deg, $background-color 25%, transparent 25%, transparent 75%, $background-color 75%, a), c;
  b: -moz-linear-gradient(45deg, $background-color 25%, transparent 25%, transparent 75%, $background-color 75%, a), c;
  @include x(a, -moz-linear-gradient(45deg, $background-color 25%, transparent 25%, transparent 75%, $background-color 75%), c);
  b: a -moz-f(1), -webkit-linear-gradient(45deg, $background-color 25%, transparent 25%, transparent 75%) no-repeat, c;
  b: a, -moz-linear-gradient(45deg, $background-color 25%, transparent 25%, transparent 75%, $background-color 75%) !important;
  $b: a, -moz-linear-gradient(45deg, $background-color 25%, transparent 25%, transparent 75%, $background-color 75%) !default;
  b: a, -moz-linear-gradient(45deg, f($background-color 25%, transparent 25%, transparent 75%, $background-color 75%, $background-color 75%)), c;
  b: a, -f(a, -moz-linear-gradient(45deg, $background-color 25%, transparent 25%, transparent 75%, $background-color 75%)), c;
  b: a,-moz-linear-gradient(45deg, $background-color 25%, transparent 25%, transparent 75%, $background-color 75%),c;
  b: a, -MOZ-linear-gradient(45deg, $background-color 25%, transparent 25%, transparent 75%, $background-color 75%), c;
  b: a, -moz-calc(11111111111111111111111111111111px + 2222222222222222222222222222222222222222222px), c;
  b: a, -#{$x}-foo(45deg, $background-color 25%, transparent 25%, transparent 75%, $background-color 75%), c;
  b: a, -$foooooooooooooooooooooooooooooooo-oooooooooooooooooooooooooooooooooooooooooooooooooooooooo, c;
}
";

#[test]
fn a_prefixed_function_after_a_comma_is_indented_once_more() {
    assert_matches_prettier("input.scss", SOURCE);
}
