#![cfg(feature = "js")]

#[path = "support/prettier.rs"]
mod prettier;

use prettier::assert_matches_prettier;

const SOURCE: &str = r#".a {
  @at-root .body--dark &, .b & {
    c: d;
  }

  @at-root .b,
  .c>.f, #{$a}, :is(.d, .e), .e[a="b,c"] {
    c: d;
  }

  @at-root .b {
    c: d;
  }

  @at-root (without: media) {
    c: d;
  }
}

@at-root .b, .c {
  d: e;
}
"#;

#[test]
fn at_root_selectors_go_one_per_line() {
    assert_matches_prettier("input.scss", SOURCE);
}
