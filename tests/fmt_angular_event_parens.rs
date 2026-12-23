#![cfg(feature = "js")]

use std::process::Command;

fn formatted(source: &str) -> String {
    let project = tempfile::tempdir().unwrap();
    let path = project.path().join("a.component.html");
    std::fs::write(&path, source).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "--no-cache", "a.component.html"])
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

#[test]
fn an_event_statement_without_a_call_or_an_assignment_is_in_parens() {
    for (statement, expected) in [
        ("false", "(false)"),
        ("(false)", "(false)"),
        ("a.b", "(a.b)"),
        ("!a", "(!a)"),
        ("a; b", "(a); (b)"),
        ("{a: 1}", "({ a: 1 })"),
        ("$event.stop();false", "$event.stop(); (false)"),
        ("a = false", "a = false"),
        ("a++", "a++"),
        ("--a", "--a"),
        ("a && b()", "a && b()"),
        ("a ? b?.() : c", "a ? b?.() : c"),
    ] {
        let expected = format!("<a (click)=\"{expected}\">x</a>\n");
        assert_eq!(
            formatted(&format!("<a (click)=\"{statement}\">x</a>\n")),
            expected,
            "{statement}"
        );
        assert_eq!(formatted(&expected), expected, "second run");
    }
}

#[test]
fn a_property_binding_has_no_parens() {
    assert_eq!(
        formatted("<a [title]=\"(b)\">x</a>\n"),
        "<a [title]=\"b\">x</a>\n"
    );
}
