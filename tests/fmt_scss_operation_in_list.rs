#![cfg(feature = "js")]

#[path = "support/prettier.rs"]
mod prettier;

use prettier::assert_matches_prettier;

const OPERATIONS: &str = ".a {
  color: oklch(from var(--color-with-a-long-name) l c h / calc(0.04 * var(--strength) * var(--more)));
  border: 1px solid $first-value-with-name + $second-value-with-a-name + $third-value $fourth;
  margin: $first-value-with-name/2 $second-value-with-a-name/2 $third-value-with-name * 2 fn($a);
  margin: 0 $first + $second;
  @include make(1px $first-value-with-a-name + $second-value-with-a-name + $third-value $fourth);
}

$a: 1px $first-value-with-a-name * $second-value-with-a-name - $third-value-with-name $fourth;
";

#[test]
fn an_operation_wraps_with_the_values_around_it() {
    assert_matches_prettier("operations.scss", OPERATIONS);
}
