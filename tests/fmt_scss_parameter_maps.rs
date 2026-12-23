#![cfg(feature = "js")]

#[path = "support/prettier.rs"]
mod prettier;

use prettier::assert_matches_prettier;

const SOURCE: &str = "@mixin a($values: (row, nowrap)) {
  a: b;
}
@mixin a($values: (a: nowrap)) {
  a: b;
}
@mixin a($a: 1, $values: (a: nowrap), $b: (a: (b: c), d: (e, f))) {
  a: b;
}
@mixin a($a, $values: (a: nowrap)) {
  a: b;
}
@mixin a($a, $values: (row, nowrap)) {
  a: b;
}
@mixin a($a, $values...) {
  a: b;
}
@function a($values: (a: nowrap)) {
  @return b;
}
@function a($values: (a, nowrap)) {
  @return b;
}
@function a($a: 1, $values: (a, nowrap)) {
  @return b;
}
@function a($values: map.get($a, b), $c: f($b, 1)) {
  @return b;
}
@function a($a, $c: f($b)) {
  @return b;
}
@mixin a($values: ()) {
  a: b;
}
@mixin a($values: ($b + 1) * 2, $c: -$b) {
  a: b;
}
";

#[test]
fn a_default_map_of_a_mixin_breaks_when_the_first_parameter_has_a_default() {
    assert_matches_prettier("input.scss", SOURCE);
}
