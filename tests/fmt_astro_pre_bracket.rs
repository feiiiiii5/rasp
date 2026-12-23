#![cfg(all(feature = "markup", feature = "js"))]

use std::process::Command;

const LONG: &str =
    "class=\"one two three four five six seven\" id=\"eight nine ten eleven twelve\"";
const BROKEN: &str =
    "\n  class=\"one two three four five six seven\"\n  id=\"eight nine ten eleven twelve\"";

fn formatted(source: &str, config: &str) -> String {
    let project = tempfile::tempdir().unwrap();
    std::fs::write(project.path().join(".prettierrc"), config).unwrap();
    let path = project.path().join("a.astro");
    std::fs::write(&path, source).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "--no-cache", "a.astro"])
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

fn check(source: &str, expected: &str, config: &str) {
    assert_eq!(formatted(source, config), expected);
    assert_eq!(formatted(expected, config), expected, "second run");
}

#[test]
fn the_bracket_of_a_broken_tag_gets_its_own_line() {
    for tag in ["pre", "textarea", "title"] {
        for body in ["a", "{b}", " {b} ", "a <b>c</b>", " ", "\n", "\n{b}\n"] {
            check(
                &format!("<{tag} {LONG}>{body}</{tag}>\n"),
                &format!("<{tag}{BROKEN}\n>{body}</{tag}>\n"),
                "{}",
            );
            check(
                &format!("<{tag} {LONG}>{body}</{tag}>\n"),
                &format!("<{tag}{BROKEN}>{body}</{tag}>\n"),
                "{\"bracketSameLine\": true}",
            );
        }
    }
}

#[test]
fn whitespace_between_the_tags_stays() {
    for source in ["<pre>\n</pre>\n", "<textarea> </textarea>\n"] {
        check(source, source, "{}");
    }
}
