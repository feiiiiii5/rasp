#![cfg(feature = "js")]

#[path = "support/prettier.rs"]
mod prettier;

use prettier::assert_matches_prettier;

const LAYERS: &str = "@layer one,two,three.four;
@layer one, two;
@layer one,two, three;
a {
  color: red;
}
";

#[test]
fn a_list_of_layers_keeps_the_spaces_after_its_commas() {
    assert_matches_prettier("layers.css", LAYERS);
    assert_matches_prettier("layers.scss", LAYERS);
    assert_matches_prettier("layers.less", LAYERS);
}
