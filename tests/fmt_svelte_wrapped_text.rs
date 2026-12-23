#![cfg(all(feature = "markup", feature = "js"))]

#[path = "support/svelte.rs"]
mod svelte;

use svelte::{check, check_with_prettier};

const IGNORE: &str = "{\"htmlWhitespaceSensitivity\": \"ignore\"}";

fn words(count: usize) -> String {
    vec!["wordwordw"; count].join(" ")
}

#[test]
fn text_after_a_block_element_gets_no_space_in_front_of_its_line() {
    let source = format!("<div>a</div> {}\n", words(10));
    let wrapped = format!("<div>a</div>\n{}\n{}\n", words(9), words(1));
    check(IGNORE, &source, &wrapped);
    check_with_prettier(IGNORE, &wrapped, &wrapped);
}
