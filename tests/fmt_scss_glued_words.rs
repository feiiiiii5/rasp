#![cfg(feature = "js")]

#[path = "support/prettier.rs"]
mod prettier;

use prettier::assert_matches_prettier;

const LISTS: &str = r#"$a: Arial/Helvetica, sans-serif;
$b: a/b, d;
$c: math.$b/c, d;
$d: #fff/2, d;
$e: $b/2/3, d;
$f: a==b, c;
$g: a%b, c;
$h: $a /m, n;
$i: 1/2, d;
$j: "a"/2, d;
$l: ("a"/2: (d: e));
$m: ($a==1: (d: e));
$n: (a%b: (d: e));
$o: ($a/2: (d: e));
$p: (-$a/2: (d: e));
$q: m(IF($condition: true, $if-true: 1));
$r: IF($condition: true, $if-true: 1);
$s: if($condition: true, $if-true: 1);
"#;

const SLASHES: &str = "$a: 1/-$b;
$b: 1/-b/2;
$c: 1/a/f(1)/2;
$d: a/f(1)/2/b;
$e: 1/a/2/b/f(1)/$b;
$f: 1/2/3/4/a;
a {
  b: 1px/2px/a/f(1)/a;
  c: f(1)/a/2/f(1)/2;
}
";

const LESS: &str = "@c: @b+1, c;
@d: a/b, c;
@e: 1/-@a;
b {
  c: 10px/-@a;
  d: (@a + 1)/-@a;
  e: @b+1, c;
}
";

const CONDITIONS: &str = "@if ($a == -$p*2) {
  b: c;
}
@if $a==$p*2 and ($a + $b)*2 > 3 {
  b: c;
}
@if ($a == -$p+2) or (1+-$q==1) {
  b: c;
}
@while ($a < $p*2) {
  b: c;
}
$a: (-$p+2);
";

const COMMENTS: &str = "$a: ( -1: 1, // one
);
$b: (1+2: 3 /* one */,);
$c: (-1: 1, // one
  a: 2, // two
);
$d: (a: (-$b: 3,), b: (1+2: 3,));
$e: (b: 1, /* one */
  /* two */ c: 3, // three
  /* four */ // five
  d: 4, /* six */ e: (f: 1),
  /* seven */
  m: n);
@each $a in (b: c, e: f, /* one */) {
  b: c;
}
@include p($a, $x: (b: c, e: f, /* one */));
";

#[test]
fn a_glued_run_that_starts_with_a_word_is_one_item_of_a_list() {
    assert_matches_prettier("input.scss", LISTS);
}

#[test]
fn a_glued_slash_after_a_word_stays_glued_until_the_word_ends() {
    assert_matches_prettier("input.scss", SLASHES);
}

#[test]
fn less_words_and_negated_variables_keep_their_slash() {
    assert_matches_prettier("input.less", LESS);
}

#[test]
fn a_condition_spaces_its_products_and_signed_sums() {
    assert_matches_prettier("input.scss", CONDITIONS);
}

#[test]
fn comments_around_the_items_of_a_map_stay_with_them() {
    assert_matches_prettier("input.scss", COMMENTS);
}
