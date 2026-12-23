#![cfg(feature = "js")]

#[path = "support/prettier.rs"]
mod prettier;

use prettier::assert_matches_prettier;

const VALUES: &str = "@mixin make($first) {
  @if $first {
    box-shadow: 0 0 0 $first-value-with-a-long-name rgba($second-value-with-a-long-name, 0.5);
    width: calc($first-value-with-a-long-name * 2 + $second-value-with-a-long-name - $third * 3);
    $sum: $first-value-with-a-long-name + $second-value-with-a-long-name + $third-value * 2;
    margin: 0 $first;

    @media print {
      box-shadow: 0 0 0 $first-value-with-a-long-name rgba($second-value-with-a-long-name, 0.5);
    }
  } @else {
    .a {
      margin: $first-value-with-a-long-name $second-value-with-a-long-name $third-value 0 0;
    }
  }

  @each $name in $names {
    margin: $first-value-with-a-long-name $second-value-with-a-long-name $third-value 0 0 0;
  }

  margin: $first-value-with-a-long-name $second-value-with-a-long-name $third-value 0 0 0 0;
}
";

#[test]
fn a_long_value_in_a_control_directive_breaks_at_every_space() {
    assert_matches_prettier("values.scss", VALUES);
}
