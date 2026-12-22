use std::process::Command;

fn formatted(source: &str) -> String {
    let project = tempfile::tempdir().unwrap();
    let path = project.path().join("a.md");
    std::fs::write(&path, source).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "--no-cache", "a.md"])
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
fn html_below_a_list_stays_outside_of_it() {
    for (source, expected) in [
        (
            " * a\n\n  <p>\n <b>b</b>\n</p>\n",
            "- a\n\n <p>\n <b>b</b>\n</p>\n",
        ),
        ("-   a\n\n   <p>\n  b\n</p>\n", "- a\n\n <p>\n  b\n</p>\n"),
        (" 1. a\n\n   <p>\n   b\n", "1.  a\n\n <p>\n   b\n"),
        (" * a\n\n  <!-- b -->\n\nc\n", "- a\n\n <!-- b -->\n\nc\n"),
        (
            "   - a\n   <!-- b\n     - x\n   -->\n- c\n",
            "- a\n\n <!-- b\n     - x\n   -->\n\n- c\n",
        ),
        (
            " - a\n\n  <!--\n  b\n  \n  c\n  --> d\n  - e\n",
            "- a\n\n <!--\n  b\n  \n  c\n  --> d\n\n- e\n",
        ),
        (
            "  1. a\n   <!-- b -->\n1. c\n",
            "1. a\n\n <!-- b -->\n\n1. c\n",
        ),
        (
            " * a\n\n  <!-- prettier-ignore -->\n  | b |\n  | - |\n",
            "- a\n\n <!-- prettier-ignore -->\n\n| b   |\n| --- |\n",
        ),
        ("> -   a\n>\n>   <p>\n>   b\n", "> - a\n>\n>  <p>\n>   b\n"),
        (
            "- a\n  -   b\n\n    <p>\n    c\n",
            "- a\n  - b\n\n   <p>\n    c\n",
        ),
    ] {
        assert_eq!(formatted(source), expected, "{source:?}");
        assert_eq!(formatted(expected), expected, "{expected:?}");
    }
}

#[test]
fn html_inside_a_list_item_and_below_other_text_keeps_its_place() {
    for source in [
        "- a\n\n  <p>\n   b\n  </p>\n",
        "a\n\n  <p>\n b\n</p>\n",
        "- a\n\n <p>\n b\n</p>\n",
    ] {
        assert_eq!(formatted(source), source, "{source:?}");
    }
}
