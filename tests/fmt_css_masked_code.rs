#![cfg(feature = "js")]

#[path = "support/prettier.rs"]
mod prettier;

use prettier::{assert_matches_prettier, format_stdin};

const KEYFRAMES: &str = "
.a{width:max(-$x,1px)}
@keyframes k{0%{a:b}from,20%{a:b}}
@mixin z{from,20%{a:b}}
";

const CALLS: &str = "
#{$s}(.b){c:d}
.a:not(#{$s}(.b)){c:d}
a{&:not(#{$s}(.c)){c:d}}
.a:is([a='#{$s}(b'], .d
  ).x{w:max(-$x,1px)}
#{$a}([b=')']) {c:d}
#{$a}(.b /* ) */ .c){c:d}
";

const SELECTORS_LIKE_PROPERTIES: &str = "
.z{a:not(#{$x}(.b)){c:d}}
a:hover > .c#{$x}(.b) .c{c:d}
.z{font: bold { family: x }}
";

const PRODUCT_AFTER_A_PERCENTAGE: &str = "
$g: #{$w}%*percentage(math.div($some-long-variable, $another-long-variable-name)) !default;
";

const ESCAPED_STRINGS: &str = "
.z{b:@z[400]}
@media (a:'~') and (b:'c'){d{e:f}}
/* @media ~\"x */ a{b:\"y\"}
";

#[test]
fn masks_leave_strings_comments_and_keyframes_alone() {
    assert_matches_prettier("keyframes.scss", KEYFRAMES);
    assert_matches_prettier("calls.scss", CALLS);
    assert_matches_prettier("strings.less", ESCAPED_STRINGS);
}

#[test]
fn a_selector_with_a_call_is_no_nested_property() {
    assert_matches_prettier("selectors.scss", SELECTORS_LIKE_PROPERTIES);
}

#[test]
fn a_product_after_an_interpolated_percentage_is_stable() {
    assert_matches_prettier("product.scss", PRODUCT_AFTER_A_PERCENTAGE);
}

#[test]
fn a_template_keeps_two_spaces_after_an_escaped_escape() {
    let rasp = std::path::Path::new(env!("CARGO_BIN_EXE_rasp"));
    for value in [r"a\\31  ${x}", r"a\\31  2px"] {
        let source = format!("const a = css`b:{value};c:d;`;\n");
        let output = format_stdin(rasp, &["fmt"], "a.ts", &source);
        assert_eq!(String::from_utf8_lossy(&output.stdout), source);
    }
}

#[test]
fn a_mask_refuses_no_text_that_parses_without_it() {
    assert_matches_prettier("slash.scss", "a{c:(#{2}%/)}\n");
}
