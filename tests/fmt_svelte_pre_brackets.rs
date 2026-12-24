#![cfg(all(feature = "markup", feature = "js"))]

use std::process::Command;

fn formatted(source: &str, config: &str) -> String {
    let project = tempfile::tempdir().unwrap();
    std::fs::write(project.path().join(".prettierrc"), config).unwrap();
    let path = project.path().join("a.svelte");
    std::fs::write(&path, source).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "--no-cache", "a.svelte"])
        .current_dir(project.path())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    std::fs::read_to_string(&path).unwrap()
}

fn check(source: &str, expected: &str) {
    assert_eq!(formatted(source, "{}"), expected);
    assert_eq!(formatted(expected, "{}"), expected, "second run");
}

const LONG: &str =
    "class=\"one two three four five six seven\" id=\"eight nine ten eleven twelve\"";

#[test]
fn the_bracket_of_a_broken_pre_tag_stays_on_its_last_attribute() {
    let attributes =
        "\n  class=\"one two three four five six seven\"\n  id=\"eight nine ten eleven twelve\"";
    for body in ["", "text", "\n  a\n    b\n", "a\n  b"] {
        check(
            &format!("<pre {LONG}>{body}</pre>\n"),
            &format!("<pre{attributes}>{body}</pre>\n"),
        );
    }
    check("<pre class=\"a\">x</pre>\n", "<pre class=\"a\">x</pre>\n");
}

#[test]
fn a_broken_textarea_tag_adds_no_whitespace_to_its_text() {
    let attributes =
        "\n  class=\"one two three four five six seven\"\n  id=\"eight nine ten eleven twelve\"";
    for (body, expected) in [
        ("", "></textarea>"),
        ("text", ">text</textarea\n>"),
        (" text ", "> text </textarea>"),
        ("a\n  b", "\n  >a\n  b</textarea\n>"),
        ("\na\n", ">\na\n</textarea>"),
    ] {
        check(
            &format!("<textarea {LONG}>{body}</textarea>\n"),
            &format!("<textarea{attributes}{expected}\n"),
        );
    }
    check(
        "<textarea class=\"a\">x</textarea>\n",
        "<textarea class=\"a\">x</textarea>\n",
    );
}

#[test]
fn a_line_comment_in_a_pre_tag_keeps_its_own_line() {
    check(
        "<pre\n  class=\"a\" // why\n>x</pre>\n",
        "<pre\n  class=\"a\" // why\n>x</pre>\n",
    );
}

#[test]
fn an_empty_inline_tag_keeps_the_attributes_that_fit_on_one_line() {
    for tag in ["iframe", "span", "Foo", "button"] {
        let class = "c".repeat(68 - 2 * tag.len());
        let expected = format!("<{tag} class=\"{class}\"\n></{tag}>\n");
        check(&format!("<{tag} class=\"{class}\"></{tag}>\n"), &expected);
    }
}

#[test]
fn a_component_named_like_a_tag_breaks_as_a_component() {
    check(
        &format!("<Textarea {LONG}>x</Textarea>\n"),
        "<Textarea\n  class=\"one two three four five six seven\"\n  id=\"eight nine ten eleven twelve\"\n>\n  x\n</Textarea>\n",
    );
}
