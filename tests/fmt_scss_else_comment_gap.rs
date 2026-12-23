#![cfg(feature = "js")]

#[path = "support/prettier.rs"]
mod prettier;

use prettier::assert_matches_prettier;

const SOURCE: &str = "@if $a {
  $b: 1;
}

// o
@else {
  $b: 2;
}
@if $a {
  $b: 1;
}
// o

@else {
  $b: 2;
}
@if $a {
  $b: 1;
} // o

// p

// r
@else if $c {
  $b: 2;
}

/* a */
/* b */ @else {
  $b: 2;
}
a {
  @if $a {
    b: 1;
  } /* c */

  // o
  @else {
    b: 2;
  }
  @if $a {
    b: 1;
  }

  @else {
    b: 2;
  }
}
";

#[test]
fn blank_lines_around_a_comment_before_else_stay() {
    assert_matches_prettier("input.scss", SOURCE);
}
