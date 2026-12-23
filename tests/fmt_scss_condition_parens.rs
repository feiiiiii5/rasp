#![cfg(feature = "js")]

#[path = "support/prettier.rs"]
mod prettier;

use prettier::assert_matches_prettier;

const CONDITIONS: &str = "@mixin m {
  @if ($first-value-with-a-name == inherit or $second-value-with-name == null or $third) {
    color: red;
  } @else if ($first-value-with-a-name == inherit and $second-value-with-a-name == null) {
    color: red;
  }
  @if ($first-value-with-a-name > $second-value-with-a-name + $third-value-with-a-name) {
    color: red;
  }
  @if ($first-value-with-a-name and $second-value-with-a-name) or ($third-value and $fourth) {
    color: red;
  }
  @if not ($first-value-with-a-name and $second-value-with-a-name and $third-value-name) {
    color: red;
  }
  @if (not make($first-value-with-a-name, $second-value-with-a-name, $third-value-name)) {
    color: red;
  }
  @if ($a == $b and $c) {
    color: red;
  }
  @if (($a)==(b)) {
    color: red;
  }
}
";

#[test]
fn a_condition_in_parentheses_breaks_at_its_operators() {
    assert_matches_prettier("conditions.scss", CONDITIONS);
}
