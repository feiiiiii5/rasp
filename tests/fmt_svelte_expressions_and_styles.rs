#![cfg(all(feature = "markup", feature = "js"))]

#[path = "support/svelte.rs"]
mod svelte;

use svelte::{check_with_prettier, rasp};

fn assert_formats(text: &str, expected: &str) {
    check_with_prettier("{}", text, expected);
}

#[test]
fn a_slash_after_a_postfix_operator_divides() {
    let script = "<script lang=\"ts\">\n  let x;\n</script>\n\n";
    for line in [
        "<p>{x! / 2} and {y! / 3}</p>\n",
        "<p>{count++ / total}/{b}</p>\n",
        "<p>{count-- / total}/{b}</p>\n",
        "<p>{a[0]! / 2}/{f()! / 3}</p>\n",
        "<p>{a.of! / 2}/{b}</p>\n",
        "<p>{of / total}/{b}</p>\n",
        "<p>{\"a\"! / 2}/{b}</p>\n",
        "<p title={x! / 2}>{y}/{z}</p>\n",
    ] {
        let page = format!("{script}{line}");
        assert_formats(&page, &page);
    }
}

#[test]
fn a_slash_after_a_not_starts_a_regex() {
    for line in [
        "<p>{!/a}/.test(x)}</p>\n",
        "<p>{x && !/a}/.test(x)}</p>\n",
        "<p>{!!/a}/.test(x)}</p>\n",
        "<p>{a + /a}/.exec(x)}</p>\n",
        "{#if /\\{/.test(x)}a{/if}\n",
        "{#if /https?:\\/\\//.test(url)}a{/if}\n",
        "{#if /'/.test(x)}a{/if}\n",
        "{#key /\\{/.test(x)}a{/key}\n",
        "{@html /\\s*\\/\\//.test(x)}\n",
        "<p>{/* c */ /\\{/.test(x)}</p>\n",
        "{#each a.filter((b) => !/}/.test(b)) as c}\n  <p>{c}</p>\n{/each}\n",
    ] {
        assert_formats(line, line);
    }
}

#[test]
fn styles_in_other_languages_stay_as_written() {
    for lang in ["stylus", "styl", "sass"] {
        let body = "\n.a\n  color red\n  .b\n    color blue\n\n      // c\n";
        let page = format!("<style lang=\"{lang}\">{body}</style>\n");
        assert_formats(&page, &page);
        let page = format!("<p>a</p>\n\n<style lang=\"{lang}\">\n    .a\n        .b\n</style>\n");
        assert_formats(&page, &page);
    }
}

#[test]
fn blank_lines_and_the_first_line_of_a_style_are_kept() {
    let page = "<style lang=\"stylus\">\n\n.a\n  color red\n\n</style>\n";
    assert_formats(page, page);
    assert_formats(
        "<style lang=\"stylus\">.a\n  color red</style>\n",
        "<style lang=\"stylus\">\n.a\n  color red\n</style>\n",
    );
    assert_formats(
        "<style lang=\"pcss\">\n.a{b: c}\n</style>\n",
        "<style lang=\"pcss\">\n  .a {\n    b: c;\n  }\n</style>\n",
    );
}

#[test]
fn an_object_with_an_index_does_not_become_a_list() {
    let page = "<p
  class={{
    wrong: \"a class for what is wrong\",
    correct: \"a class for what is correct\",
  }[kind]}
>
  a
</p>
";
    assert_formats(page, page);
    let object =
        "{ aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa: 1, bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb: 2 }[x]";
    for page in [
        format!("{{{object}}}\n"),
        format!("{{#if {object}}}a{{/if}}\n"),
    ] {
        let formatted = rasp("{}", &page);
        assert_eq!(formatted.matches('[').count(), 1, "{formatted}");
    }
}

#[test]
fn an_arrow_that_assigns_keeps_its_code() {
    let formatted = rasp("{}", "<button on:click={e => open = !open}>x</button>\n");
    let code: String = formatted
        .chars()
        .filter(|c| !matches!(c, '(' | ')' | ' ' | '\n'))
        .collect();
    assert_eq!(code, "<buttonon:click={e=>open=!open}>x</button>");
    assert!(formatted.contains("{(e) => "), "{formatted}");
}

#[test]
fn styles_that_do_not_parse_stay_as_written() {
    let page = "<style>\n.a { color: red\n   .b\n     color blue }}\n</style>\n";
    assert_eq!(rasp("{}", page), page);
}
