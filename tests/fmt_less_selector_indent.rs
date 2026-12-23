#![cfg(feature = "js")]

#[path = "support/prettier.rs"]
mod prettier;

use prettier::assert_matches_prettier;

const SOURCE: &str =
    ".a-@{b}:not(.dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd-xxxxxxxxxxxxxx) {
  a: b;
}
.@{b}:not(.dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd-xxxxxxxxxxxxxx) {
  a: b;
}
.@{b}-c:not(.dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd-xxxxxxxxxxxxxx) {
  a: b;
}
.@{b}@{c}:not(.dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd-xxxxxxxxxxxxxx) {
  a: b;
}
#@{b}:not(.dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd-xxxxxxxxxxxxxx) {
  a: b;
}
@{b}:not(.dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd-xxxxxxxxxxxxxx) {
  a: b;
}
.a@{b}c:not(.dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd-xxxxxxxxxxxxxx) {
  a: b;
}
.a.@{b}:not(.dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd-xxxxxxxxxxxxxx) {
  a: b;
}
.x .@{b}:not(.dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd-xxxxxxxxxxxxxx) {
  a: b;
}
a@{b}:not(.dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd-xxxxxxxxxxxxxx) {
  a: b;
}
.a-@{b}-@{c}:not(.dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd-xxxxxxxxxxxxxx) {
  a: b;
}
@{b}-c:not(.dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd-xxxxxxxxxxxxxx) {
  a: b;
}
@{b} .c:not(.dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd-xxxxxxxxxxxxxx) {
  a: b;
}
@{b}.c:not(.dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd-xxxxxxxxxxxxxx) {
  a: b;
}
@{b}@{c}:not(.dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd-xxxxxxxxxxxxxx) {
  a: b;
}
.a:not(.dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd-xxxxxxxxxxxxxx) {
  a: b;
}
.a.b:not(.dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd-xxxxxxxxxxxxxx) {
  a: b;
}
a.b:not(.dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd-xxxxxxxxxxxxxx) {
  a: b;
}
.p {
  &-@{b}:not(.dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd-xxxxxxxxxxxxxx) {
    a: b;
  }
}
.p {
  &.@{b}:not(.dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd-xxxxxxxxxxxxxx) {
    a: b;
  }
}
.@{b} > .c:not(.dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd-xxxxxxxxxxxxxx) {
  a: b;
}
";

#[test]
fn an_interpolated_name_counts_as_two_parts_of_a_selector() {
    assert_matches_prettier("input.less", SOURCE);
}
