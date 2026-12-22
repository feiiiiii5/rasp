use std::process::Command;

fn formatted(source: &str) -> String {
    let project = tempfile::tempdir().unwrap();
    let path = project.path().join("a.md");
    std::fs::write(&path, source).unwrap();
    let mut runs = Vec::new();
    for _ in 0..2 {
        let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
            .args(["fmt", "--no-cache", "a.md"])
            .current_dir(project.path())
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{source:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        runs.push(std::fs::read_to_string(&path).unwrap());
    }
    assert_eq!(runs[0], runs[1], "second run of {source:?}");
    runs.swap_remove(0)
}

#[test]
fn a_tag_line_outside_a_list_or_a_quote_stays_there_with_the_lines_below_it() {
    for source in [
        "- a\n<br>\n",
        "- a\n<br>\nb\n",
        "- a\n<br>\n<br>\nb\n",
        "- [ ] a\n<br>\nb\n",
        "> a\n<br>\nb\n",
        "> - a\n<br>\nb\n",
        "- a\n  - b\n<br>\nc\n",
        "- a\n<br>\n- b\n<br>\n",
        "- a  \n<br>\nb\n",
        "- a\n- b\n<br>\n\n## c\n",
        "<Note>\n\n1. a\n2. b\n</Note>\n",
        "1. a\n\n   b\n</Note>\n\nc\n",
        "- _a_\n</b>\n_b_ `c`\nd\n",
        "---\nt: 1\n---\n\n- a\n<br>\nb\n",
    ] {
        assert_eq!(formatted(source), source, "{source:?}");
    }
    for (source, expected) in [
        (
            "1. Run `x`\n<br>\n    Or `y`:\n    ```sh\n    z\n    ```\n\n2. Add\n",
            "1. Run `x`\n<br>\nOr `y`:\n\n   ```sh\n   z\n   ```\n\n2. Add\n",
        ),
        ("* a\n<br>\n  *b*\n\n  c\n", "- a\n<br>\n_b_\n\n  c\n"),
        ("- é\r\n<br>\r\nb\r\n", "- é\n<br>\nb\n"),
    ] {
        assert_eq!(formatted(source), expected, "{source:?}");
    }
}

#[test]
fn a_tag_line_stays_in_the_outer_item_or_quote_it_belongs_to() {
    for source in [
        "> - a\n> <br>\n> b\n",
        "- a\n  - b\n  <br>\n  c\n",
        "- a\n  - b\n  <br>\nc\n",
        "- a\n  - b\n  <br>\n  <img src=\"c\">\n\n- d\n",
        "1. a\n   - b\n   - c\n   <br/>\n\n2. d\n",
        "- a\n  > b\n  <br>\n  c\n",
        "> - a\n>   - b\n>   <br>\n>   c\n",
        "- a\n  - b\n    - c\n    <br>\n  <br>\n",
    ] {
        assert_eq!(formatted(source), source, "{source:?}");
    }
    for (source, expected) in [
        ("- a\n <br>\n- b\n", "- a\n<br>\n- b\n"),
        (
            "4. a:\n    - b\n    - c <br/>\n    <img src=\"d\" />\n\n5. e\n",
            "4. a:\n   - b\n   - c <br/>\n   <img src=\"d\" />\n\n5. e\n",
        ),
        (
            "*   a\n    *   b\n    <br>\n    _c_\n\n    d\n",
            "- a\n  - b\n  <br>\n  _c_\n\n  d\n",
        ),
        ("- a\n    <br>\n", "- a\n  <br>\n"),
        ("1. a\n<br>\n   b\n", "1. a\n<br>\nb\n"),
    ] {
        assert_eq!(formatted(source), expected, "{source:?}");
    }
}

#[test]
fn other_tag_lines_stay_where_they_are() {
    for source in [
        "- a\n\n<br>\n\nb\n",
        "a\n<br>\nb\n",
        "- a\n\n  <br>\n  *b*\n",
        "<div>\n\n- a\n\n</div>\n",
        "- a\n- <br>\n",
        "> a\n>\n> > <br>\n",
        "- `a`\n\n```text\n- a\n<br>\n```\n",
    ] {
        assert_eq!(formatted(source), source, "{source:?}");
    }
}
