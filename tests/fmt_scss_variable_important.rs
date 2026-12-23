#![cfg(feature = "js")]

#[path = "support/prettier.rs"]
mod prettier;

use prettier::assert_matches_prettier;

const VARIABLES: &str = r#"$a: "One Font", mono !important;
$a: one two, three four !important;
$a: (b, c) !important;
$a: (b: c) !important;
$a: b, c /* d */ !important;
$a: b !important;
$a: make($first, (b: c)) !important;
$a-name-of-a-variable: "One Font", "Another Font With A Long Name", mono, serif !important;
$a: a-name-of-a-value another-name-of-a-value-that-is-long a-third-name-of-a-value !important;

.a {
  $b: "One Font", mono !important;
}
"#;

#[test]
fn an_important_variable_breaks_as_without_it() {
    assert_matches_prettier("variables.scss", VARIABLES);
}
