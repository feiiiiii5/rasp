#![cfg(feature = "js")]

#[path = "support/prettier.rs"]
mod prettier;

use prettier::assert_matches_prettier;

const IMPORTS: &str = r#"@import 'first' source('../');
@import "second" source("../") layer(base);
@import "third" theme(static,'a');
@import "fourth" source(none);
@import "fifth" screen and (min-width: 100px);
"#;

#[test]
fn a_function_after_an_import_is_printed_like_a_value() {
    assert_matches_prettier("imports.css", IMPORTS);
    assert_matches_prettier("imports.scss", IMPORTS);
}
