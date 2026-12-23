#![cfg(feature = "js")]

#[path = "support/prettier.rs"]
mod prettier;

use prettier::assert_matches_prettier;

const SCSS: &str = r##"$a: "[class^=\"#{$c}\"]";
$a: '[class^=\'#{$c}\']';
$a: 'a \'b\' #{$c}';
$a: "a \"b\" 'c' #{$d}";
$a: "#{map.get($a, 'b')}";
$a: '#{map.get($a, "b")}';
$a: "#{map.get($a, "b")}";
$a: '".5" #{$a}';

a[b="\"#{$a}\""] {
  b: "\"#{$a}\"";
  @include a("\"#{$a}\"");
}
"##;

const LESS: &str = r#"@a: "[c=\"@{b}\"]";
@a: '[c=\'@{b}\']';
a {
  b: ~"\"@{b}\"";
}
"#;

#[test]
fn a_string_with_interpolation_takes_the_quotes_that_need_no_escape() {
    assert_matches_prettier("strings.scss", SCSS);
    assert_matches_prettier("strings.less", LESS);
}
