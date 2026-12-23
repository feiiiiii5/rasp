#![cfg(feature = "js")]

#[path = "support/prettier.rs"]
mod prettier;

use prettier::assert_matches_prettier;

const MAPS: &str = "a {
  @include p(height, $replace: (height: $height));
  @include t.p($a, $replace: (height: $height, width: $width), $b: 2);
  @include p($a: 1, $replace: (height: $height));
  @include p($a, $x: (b: (c, d), e: (f: g)));
  @include p($a, $x: (b: c)) {
    c: d;
  }
  b: p(height, $replace: (height: $height));
  b: p($replace: (height: $height));
  $x: p(height, $replace: (height: $height));
}
@include foo.bar($a, $config: (aaaaaaaaaaaaaaaaaa: bbbbbbbbbbbbbbbbbbbbbbbbb, ccccccccccccccccccccccc: ddddddddddddddddddddd, ee: ff));
@include foo.bar($a, $config: (
  // one
  a: b,

  // two
  ccc: map.get($a, b),
  ee: ff, // three
));
";

const SOURCE: &str = r#"$a: rgba($color: #000000, $alpha: 0);
$b: rgba($color: #000000, $alpha: 0) !default;
$c: map.get($map: $m, $key: "a");
$d: f($x: 1, $l..., $m...);
$e: f($x: (a: b));
$f: f($x: 1,

  $y: 2);
$h: g(1, f($x: 1));
$i: 1px solid rgba($color: red, $alpha: 0);
$j: f($x: 1 /* y */);
$k: f($x: 1 // y
);
$l: if($condition: $x, $if-true: 1, $if-false: 2);
$m: f($y, $x: 1);
$n: f($x: 1) + 2;

a {
  $o: f($x: 1) !global;
  b: rgba($color: red, $alpha: 0);
  d: f($x: 1,

    $y: 2);
  --c: #{f($x: 1)};
}

@include f($x: 1);
"#;

#[test]
fn a_variable_set_by_a_call_with_keyword_arguments_prints_one_per_line() {
    assert_matches_prettier("input.scss", SOURCE);
}

#[test]
fn a_map_after_an_unnamed_argument_stays_on_one_line_when_it_fits() {
    assert_matches_prettier("input.scss", MAPS);
}
