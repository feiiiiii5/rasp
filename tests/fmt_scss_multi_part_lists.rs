#![cfg(feature = "js")]

#[path = "support/prettier.rs"]
mod prettier;

use prettier::assert_matches_prettier;

const SCSS: &str = r#"$font: #{$a}, serif;
$sizes: $a + $b, $c;

.#{$m}-#{$p} {
  animation-name: #{$m}-#{$p}-leave, #{$m}-opacity-leave;
  font-family: b, #{$a}-c !important;
  font-family: not $a, c;
  font-family: "a#{$b}", c;
  font-family: $a/$b, c;
  font-family: f(#{$a}, b), c;
  font-family: -#{$a}, c;
  font-family: -$a, c;
  width: calc(#{$a} * 2), $b * 2;
  margin: ($a + $b), c;
  --list: #{$a}, b;
  #{$p}-x: a#{$b}, c;
}

@include m(#{$a}, b);
@each $i in #{$a}, b {
  c {
    d: $i;
  }
}
"#;

const LESS: &str = r#"@list: @@a, b;

.a {
  p: @a + 1, b;
  p: @a*3, b;
  p: @a, b;
  p: -@a, b;
  p: ~"a", b;
}
"#;

#[test]
fn a_list_with_a_computed_item_has_one_item_per_line() {
    assert_matches_prettier("input.scss", SCSS);
    assert_matches_prettier("input.less", LESS);
}
