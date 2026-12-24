#![cfg(feature = "js")]

#[path = "support/prettier.rs"]
mod prettier;

use prettier::assert_matches_prettier;

const CONDITIONS: &str = "@if $a == one {
  .b {
    c: d;
  }
}
@else if $a == two {
  .b {
    c: d;
  }
}

@else if $a == three {
  .b {
    c: d;
  }
}
/* e */
@else if $a == four {
  .b {
    c: d;
  }
}
.f {
  @if $a { c: d }
  @else if $b { c: e }
}
";

#[test]
fn an_else_in_plain_css_follows_the_closing_brace() {
    assert_matches_prettier("conditions.css", CONDITIONS);
}
