#![cfg(feature = "js")]

#[path = "support/prettier.rs"]
mod prettier;

use prettier::assert_matches_prettier;

const BRANCHES: &str = "@mixin make($a, $b) {
  @if $a {
    color: red;
  }

  // about the second
  @else if $b {
    color: blue;
  }
  // about the last

  /* and more */

  @else {
    color: green;
  }

  @if $a {
    color: red;
  } @else {
    color: green;
  }
}
";

#[test]
fn empty_lines_around_a_comment_before_else_are_kept() {
    assert_matches_prettier("branches.scss", BRANCHES);
}
