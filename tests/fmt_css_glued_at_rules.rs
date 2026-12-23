#![cfg(feature = "js")]

#[path = "support/prettier.rs"]
mod prettier;

use prettier::assert_matches_prettier;

const CSS: &str = r#"@charset"utf-8";
@import"a.css";
@import'b.css'layer(x) print;
@import"c.css" screen and (min-width:1px);
@namespace"d";
@plugin"e";
@config'f.js';
@source"../g";
@page:first{a:b}
"#;

const SCSS: &str = r#"@charset"utf-8";
@use"a";
@forward"b"show c;
@import"d.css";
@import"e.css"layer(x) screen and (min-width:1px);
@import"f","g";
@import'h';

@function i() {
  @warn"j";
  @debug'k';
  @return "l";
}

@keyframes"m" {
  from {
    a: b;
  }
}

@page:first {
  a: b;
}
"#;

#[test]
fn a_string_glued_to_an_at_rule_is_spaced_and_quoted() {
    assert_matches_prettier("a.css", CSS);
    assert_matches_prettier("a.scss", SCSS);
}
