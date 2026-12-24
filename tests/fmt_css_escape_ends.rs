#![cfg(feature = "js")]

#[path = "support/prettier.rs"]
mod prettier;

use prettier::assert_matches_prettier;

const HACKS: &str = r"a {
  outline: thin dotted \9 !important;
  vertical-align: middle\0 ;
  width: 1px\9 ;
  height: 1px\9 !important;
  color: red\9 , b;
  margin: f(a\9 );
  content: \31 a \31 ;
  --k: \9 ;
  --l: é\9 , b;
}
";

#[test]
fn a_space_that_ends_an_escape_is_not_printed_twice() {
    for name in ["hacks.css", "hacks.scss", "hacks.less"] {
        assert_matches_prettier(name, HACKS);
    }
}
