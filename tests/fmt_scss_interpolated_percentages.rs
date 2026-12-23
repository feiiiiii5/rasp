#![cfg(feature = "js")]

#[path = "support/prettier.rs"]
mod prettier;

use prettier::assert_matches_prettier;

const SOURCE: &str = r##"$m: (a: #{$w}%, b: 1);
$m: f($a: #{$w}%, $b: 1);
$m: f(#{$w}%, 1);
$m: (#{$w}%, 1);
$m: #{$w}%, 1;
$m: (a: #{$w}%/2, b: 1);
$m: (a: (#{$w}%, 2), b: 1);
$m: f(#{$w}%, $b...);
$m: (a: 1 + #{$w}%, b: 1);
$m: (a: $x %, b: 1);
$m: (a: 2 %);
$m: (a: 1, b: $b %,);
$x: f($a: $b, $c: calc(100% - #{$w}%));
a { b: calc(100% - #{$w}%); }
a { b: calc((100% - #{$w}%) / 2); }
a { b: calc(#{$w}% - 10px); }
a { b: calc(#{$w}% + #{$v}%); }
a { b: f(calc(#{$w}% + #{$v}%), 1); }
$m: (a: calc(#{$w}% + #{$v}%), b: 1);
a { b: "#{$w}%, 1"; /* #{$w}%, */ c: #{$w}% !important; d: $a % 2; e: #{$w}% }
%p { a: b } a { @extend %p; }
a { b: url(#{$w}%/x%20y); c: é #{"é"}%, d; }
"##;

#[test]
fn a_percent_sign_after_an_interpolation_ends_its_value() {
    assert_matches_prettier("input.scss", SOURCE);
}
