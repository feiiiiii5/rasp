#![cfg(feature = "js")]

#[path = "support/prettier.rs"]
mod prettier;

use prettier::assert_matches_prettier;

const MODULES: &str = r#"@forward "@example/theme-core/scss/components/overlay/variables-of-it.scss" with (
  $overlay-bg: $overlay-bg, $b: (a: b)
);
@forward "@example/theme-core/scss/components/overlay/variable-of-it.scss" with (
  $overlay-bg: $overlay-bg
);
@forward "@example/theme-core/scss/components/overlay/variables-of.scss" as a-* with ($a: b);
@use "@example/theme-core/scss/components/overlay/variables-of-it.scss" as foo with ($a: b, $c: 1);
@use "@example/theme-core/scss/components/overlay/variables-of-it-and-more-words.scss" with (
  $a: b, // c
  /* d */
  $c: 1
);
@use "é/@example/theme-core/scss/components/overlay/variables-of-the-é.scss" with ($a: b);
@use "a" with ($a: b);
@use "@example/theme-core/scss/components/overlay/variables-of-it-and.scss" as *;
@use "@example/theme-core/scss/components/overlay/variables-of-it-and.scss" as a;
@use "@example/theme-core/scss/components/overlay/variables-of-it.scss" as * with ($a: b);
"#;

#[test]
fn settings_of_a_module_with_a_long_path_start_on_the_next_line() {
    assert_matches_prettier("modules.scss", MODULES);
}

#[test]
fn settings_of_a_module_keep_carriage_returns() {
    assert_matches_prettier("modules.scss", &MODULES.replace('\n', "\r\n"));
}
