#![cfg(feature = "js")]

#[path = "support/prettier.rs"]
mod prettier;

use prettier::assert_matches_prettier;

const CONDITIONS: &str = r#"@function f($a, $b) {
  @if not ($a == "") {
    @return 1;
  }
  @if not ($a) or ($b) {
    @return 2;
  } @else if not ($a) {
    @return 3;
  }
  @if not $a {
    @return 4;
  }
  @if $a and not ($b) {
    @return 5;
  }
  @if not ($first-long-name == "" and $second-long-name == "one" and $third-long-name) {
    @return 6;
  }
  @while not ($a) {
    $a: not ($b);
  }
  @debug not ($a);
  @return not ($a);
}
"#;

#[test]
fn a_leading_not_is_glued_to_its_parenthesis() {
    assert_matches_prettier("conditions.scss", CONDITIONS);
}
