#![cfg(feature = "js")]

#[path = "support/prettier.rs"]
mod prettier;

use prettier::assert_matches_prettier;

const INCLUDES: &str = ".a {
  @include make($list) using ($one, $two) {
    color: red;
  }
  @include make-one-with-a-long-name($first-argument) using ($one, $two, $three-long) {
    color: red;
  }
  @include make-one($first-argument-long, $second-argument-long, $third-argument-long-too) using ($one) {
    color: red;
  }
  @include make using ($one-with-a-long-name, $two-with-a-long-name, $three-with-a-long-name, $four) {
    color: red;
  }
  @include make($list) using($one) {
    color: red;
  }
  @include make((one: 1)) /* a */ using /* b */ ($one: 1, $two...) {
    color: red;
  }
}
";

#[test]
fn the_parameters_after_using_move_to_the_next_line_together() {
    assert_matches_prettier("includes.scss", INCLUDES);
}
