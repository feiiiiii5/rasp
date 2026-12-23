#![cfg(feature = "js")]

#[path = "support/prettier.rs"]
mod prettier;

use prettier::assert_matches_prettier;

const BLOCKS: &str = r#"a {
  grid-template-columns: 1fr
    /* one */
    2fr;
  grid-template-areas: "a b" /* one */
    "c d";
  grid-template-areas: "a b"
    /* one */ "c d";
  grid-template-areas: "a b" /* one */ "c d";
  grid-template-columns: 1fr 2fr;
}
"#;

const LINES: &str = r#"a {
  grid-template-areas: "a b"
    // one
    "c d";
  grid-template-columns: 1fr // one
    2fr;
}
"#;

const LEADING: &str = r#"a {
  grid-template-columns:
    // one
    minmax(0, 1fr)
    // two
    2fr;
  grid-template-areas: // one
    "a b"
    "c d";
  grid-template-columns:
    // one
    1fr;
}
"#;

#[test]
fn a_comment_between_grid_rows_counts_as_a_row() {
    assert_matches_prettier("blocks.css", BLOCKS);
    assert_matches_prettier("blocks.scss", BLOCKS);
    assert_matches_prettier("blocks.less", BLOCKS);
    assert_matches_prettier("lines.scss", LINES);
    assert_matches_prettier("lines.less", LINES);
}

#[test]
fn an_scss_comment_before_grid_rows_is_followed_by_an_empty_line() {
    assert_matches_prettier("leading.scss", LEADING);
}
