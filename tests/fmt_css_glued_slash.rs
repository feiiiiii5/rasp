#![cfg(feature = "js")]

#[path = "support/prettier.rs"]
mod prettier;

use prettier::assert_matches_prettier;

const CSS: &str = "a {
  grid-row: 1/span 2;
  grid-column: span 2/span 3;
  grid-area: 1/span 2/3/span 4;
  grid-area: a/b/c/d;
  grid-row: 1/3;
  grid-row: var(--a)/span 2;
  grid-row: 1/var(--b);
  grid-template: 1fr/auto;
  grid-template: [a] 1fr/[b] 2fr;
  aspect-ratio: 16/9;
  background: 0 0/cover;
  background: center/cover;
  font: 12px/normal a;
  font: var(--b)/var(--a) a;
  color: rgb(1 2 3/var(--a));
  color: rgb(1 2 3/50%);
  x: 1/a/3;
  x: a/1/b;
  x: 1/#000;
  --x: 1/span 2;
  --x: var(--a)/var(--b);
}
";

const SCSS: &str = "$a: 1px/$b $c;
$a: $b/2;
$a: $b/$c;
$a: fn($b)/2;
$a: (a: 1/$b);
a {
  margin: -$a/$b;
  margin: 1/$a/2/$b;
  grid-row: $a/span 2;
  width: percentage(1/$b);
  width: 2/map.get($a, b);
}
";

const LESS: &str = "@a: @b/2;
@a: (@b/@c);
a {
  margin: -@a/2;
  margin: (@a*2/3);
  margin: (@a + @b)/2;
  margin: ((@a + @b)/@c);
  font: 12px/@b c;
  grid-row: 1/span @a;
  width: percentage(@a/@b);
}
";

#[test]
fn a_glued_slash_beside_a_word_gets_spaces() {
    assert_matches_prettier("slash.css", CSS);
    assert_matches_prettier("slash.scss", CSS);
    assert_matches_prettier("slash.less", CSS);
}

#[test]
fn a_glued_slash_beside_a_variable_gets_spaces_where_it_is_an_operator() {
    assert_matches_prettier("variables.scss", SCSS);
    assert_matches_prettier("variables.less", LESS);
}
