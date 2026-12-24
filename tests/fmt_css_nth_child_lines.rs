#![cfg(feature = "js")]

#[path = "support/prettier.rs"]
mod prettier;

use prettier::assert_matches_prettier;

const SELECTORS: &str = ".a:nth-child(
    n
      + 2
      of
      .b
  ) {
  c: d;
}
.a:nth-child(2n
  -1) {
  c: d;
}
.a:nth-last-child(2N
  +
  1 of .c) {
  c: d;
}
.a:nth-child(2n  -  1) {
  c: d;
}
";

#[test]
fn a_position_over_several_lines_goes_on_one_line() {
    assert_matches_prettier("selectors.css", SELECTORS);
}
