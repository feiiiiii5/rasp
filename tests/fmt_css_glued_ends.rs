#![cfg(feature = "js")]

#[path = "support/prettier.rs"]
mod prettier;

use prettier::assert_matches_prettier;

const SCSS: &str = "a {
  width: 100px\\9 /* IE8 */;
  color: red\\9 /* IE */;
  height: 10px\\9 / 2;
  margin: [a]/[b];
  c: [a]/fn(1);
  d: [a]/a;
  e: fn(1)/[b];
  f: url(#{$a}/b+c.png);
  g: url($a+\"b+c\");
  h: url($a+$b);
  i: fn([a]-b + /* c */ c, 1);
}
@mixin m($a: 1 + (b, c)) {
}
@function m($a: 1, $b: 2 * ($b, $c)) {
}
@use \"a\" with ($a: 1 + (b, c));
b {
  @extend .a!optional;
  @extend .a   !optional;
  @extend .a-#{$b},.c[d='x'];
}
";

#[test]
fn escapes_brackets_and_concatenations_keep_what_is_glued() {
    assert_matches_prettier("input.scss", SCSS);
}
