#![cfg(feature = "js")]

#[path = "support/prettier.rs"]
mod prettier;

use prettier::assert_matches_prettier;

const SELECTORS: &str = r#".#{$media-prefix}#{$pseudoclass}#{$separator}#{ns("utility")}#{$selector}:#{$pseudoclass} {
  a: b;
}

.#{$class-prefix}#{$helpers-prefix}size-#{$i}#{if($target == "", "", "-" + $target)}:hover {
  &:not(.#{$class-prefix}#{$helpers-prefix}size-#{$i}#{if($target == "", "é", "-" + $target)}) {
    a: b;
  }
}

@each $a in $b {
  .#{$media-prefix}#{$pseudoclass}#{$separator}#{ns("utility", "another")}#{$selector} {
    a: b;
  }
}
"#;

#[test]
fn a_call_in_a_selector_stays_on_one_line() {
    assert_matches_prettier("selectors.scss", SELECTORS);
    assert_matches_prettier("selectors.scss", &SELECTORS.replace('\n', "\r\n"));
}
