#![cfg(feature = "js")]

#[path = "support/prettier.rs"]
mod prettier;

use prettier::assert_matches_prettier;

const MAPS: &str = "$a: (
  #{$name}: (
      one: 1,
      two: 2,
    )
);
$b: (
  name: (
    one: 1,
  ),
);
";

#[test]
fn a_map_value_keeps_the_indentation_of_its_entry() {
    assert_matches_prettier("maps.scss", MAPS);
}
