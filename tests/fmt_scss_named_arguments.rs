#![cfg(feature = "js")]

#[path = "support/prettier.rs"]
mod prettier;

use prettier::assert_matches_prettier;

const CALLS: &str = r#"$a: fn($b: 1);
$a: fn($b: 1, 2);
$a: fn($b: "x", $c: 2) !default;
$a: gn(fn($b: 1));
$a: 1 + fn($b: 1);
$a: name.fn($b: 1);
$a: fn(1, $b: 1);
$a: if($condition: true, $if-true: 1, $if-false: 2);

.a {
  $b: fn($c: 1);
  width: fn($b: 1);
  @include c($d: fn($e: 1));
}
"#;

#[test]
fn a_variable_puts_the_named_arguments_of_a_call_on_their_own_lines() {
    assert_matches_prettier("calls.scss", CALLS);
}
