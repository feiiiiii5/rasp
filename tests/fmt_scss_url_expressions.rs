#![cfg(feature = "js")]

#[path = "support/prettier.rs"]
mod prettier;

use prettier::assert_matches_prettier;

const SOURCE: &str = "a {
  b: url($aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa + $bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb + $ccccccccccccc);
  b: url($aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa+$bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb+'ccccccccccccccc');
  b: url('aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa' + foo($bbbbbbbbbbbbbbbbbbbbbbbbbbb, $bbbbbbbbbbbbbbbbbbbbbb) + 'c');
  b: url('aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa' + $dddddddddddddddddddddddddddddddddddddddddddd + '?a') format('woff'), url('b' + $c);
  $b: url('aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa' + $dddddddddddddddddddddddddddddddddddddddddddd + '?aaaaaaaaaaaa');
  @include b(url('aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa' + $dddddddddddddddddddddddddddddddddddddddddddd + '?aaaaaaaaaaaa'));
  $c: (a: url('aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa' + $dddddddddddddddddddddddddddddddddddddddddddd + '?aaaaaaaaaaaa'), b: c);
}
@import url($aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa + $bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb + $ccccccccccccc);
";

#[test]
fn an_expression_inside_url_stays_on_one_line() {
    assert_matches_prettier("input.scss", SOURCE);
}
