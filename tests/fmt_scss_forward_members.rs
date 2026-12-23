#![cfg(feature = "js")]

#[path = "support/prettier.rs"]
mod prettier;

use prettier::assert_matches_prettier;

const SOURCE: &str = r#"@forward "@smui/common/theme/all-theme-deprecated-xxxxxxxxxxx" hide $mdc-theme-red-50, $mdc-theme-red-100;
@forward "@smui/common/theme/all-theme-deprecated-xxxxxxxxxxxxxxxxxxxxx" hide $mdc-theme-red-50;
@forward "@smui/common/theme/all-theme-deprecated-xxxxxxxxxxxxx" as mdc-* hide $mdc-theme-red-50;
@forward "@smui/common/theme/all-theme-deprecated-xxxxxxxxxxxxx" as mdc-* hide $mdc-theme-red-50, $mdc-theme-red-100, $mdc-theme-red-200, $mdc-theme-red-300, $mdc-theme-red-400, $mdc-theme-red-500;
@forward "a" as mdc-* hide $mdc-theme-red-50, $mdc-theme-red-100, $mdc-theme-red-200, $mdc-theme-red-300, $mdc-theme-red-400, $mdc-theme-red-500;
@forward "a" as mdc-* show mdc-theme-red-50, mdc-theme-red-100, $mdc-theme-red-200, $mdc-theme-red-300, $mdc-theme-red-400, $mdc-theme-red-500;
@forward "a" show mdc-theme-red-50, mdc-theme-red-100, $mdc-theme-red-200, $mdc-theme-red-300, $mdc-theme-red-400, $mdc-theme-red-500;
@forward "a" with ($a: 1, $b: 2);
@forward "a" as b-* with ($a: 1, $b: 2 !default);
@forward "@smui/common/theme/all-theme-deprecated-xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx" as mdc-* hide $mdc-theme-red-50, $mdc-theme-red-100, $mdc-theme-red-200, $mdc-theme-red-300, $mdc-theme-red-400, $mdc-theme-red-500;
@forward "a" show b /* one */, c, d;
@forward "a" as b-* hide c;
"#;

#[test]
fn the_first_member_belongs_to_the_text_before_it() {
    assert_matches_prettier("input.scss", SOURCE);
}
