#![cfg(feature = "js")]

#[path = "support/prettier.rs"]
mod prettier;

use prettier::assert_matches_prettier;

const RANGES: &str = "@media (width>=1px) {
  a {
    color: red;
  }
}
@media (width >=1px) and (width<= 2px), (1px<width<=2px), (width  >  1px) {
  a {
    color: red;
  }
}
@media (width /* a */ >= /* b */ 1px) {
  a {
    color: red;
  }
}
";

#[test]
fn a_media_range_keeps_the_spaces_around_its_comparison() {
    assert_matches_prettier("ranges.css", RANGES);
    assert_matches_prettier("ranges.scss", RANGES);
    assert_matches_prettier("ranges.less", RANGES);
}
