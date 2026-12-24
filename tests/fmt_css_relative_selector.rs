#![cfg(feature = "js")]

#[path = "support/prettier.rs"]
mod prettier;

use prettier::assert_matches_prettier;

const SELECTORS: &str = ".first:has(
  > .second:is(
      .a-class-with-a-long-name,
      .another-class-with-a-long-name,
      .the-last-class-with-a-long-name
    )
) {
  color: red;
}

.first:has(
  .second:is(
    .a-class-with-a-long-name,
    .another-class-with-a-long-name,
    .the-last-class-with-a-long-name
  )
) {
  color: red;
}

.first:has(> .second:is(.a, .b)) {
  color: red;
}
";

#[test]
fn a_leading_combinator_counts_for_the_indentation() {
    assert_matches_prettier("selectors.css", SELECTORS);
}
