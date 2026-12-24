#![cfg(feature = "js")]

#[path = "support/prettier.rs"]
mod prettier;

use prettier::assert_matches_prettier;

const CONDITIONS: &str = r#"@mixin m {
  @if type-of($value-with-a-name) == "string" and slice($value-with-name, 1) == "--" {
    color: red;
  } @else if type-of($value) == "string" and slice($value-with-name-long, 1) == "--" {
    color: red;
  }
  @if type-of($value-with-a-name) == "string" and slice($value-with-name, 1, 2) == "--" {
    color: red;
  }
  @if type-of($value-with-a-name) == "string" and slice($value-name, 1) == "--" {
    color: red;
  }
  @while type-of($value-with-a-name) == "string" or slice($value-name, 1, 2) == "--" {
    color: red;
  }
}
"#;

#[test]
fn a_condition_that_fits_stays_on_one_line_before_its_brace() {
    assert_matches_prettier("conditions.scss", CONDITIONS);
}
