#![cfg(feature = "js")]

#[path = "support/prettier.rs"]
mod prettier;

use prettier::assert_matches_prettier;

const INTERPOLATIONS: &str = r#"$a: (
  one: #{(1, 2)},
);
$b: #{("a string that is quite long to fill up", "another string that is as long as that")};
$c: #{make($first-value-with-a-name, $second-value-with-a-name, $third-value-with-a-name)};
$d: #{(a: 1, b: 2)};
"#;

#[test]
fn a_list_in_an_interpolation_is_not_a_map_entry() {
    assert_matches_prettier("interpolations.scss", INTERPOLATIONS);
}
