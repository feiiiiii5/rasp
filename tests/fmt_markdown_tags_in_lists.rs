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
fn list_content_below_a_template_tag_stays_in_its_item() {
    for list in [
        "* a\n{% if b %}\n  * c\n{% endif %}\n* d\n",
        "- a\n{{- if .B }}\n  - c\n{{- end }}\n",
        "*   a\n{% if b %}\n    *   c\n\n    text\n{% endif %}\n*   d\n",
        "1. a\n{% if b %}\n{% if c %}\n   text\n{% endif %}\n{% endif %}\n2. d\n",
        "- a\n{% if b %}\n\n  text\n{% endif %}\n",
        "1. a\n  {{< b >}}\n  c\n  {{< /b >}}\n\n   ```sh\n   d\n   ```\n",
        "1. a\n{{< b >}}\nc\n{{< /b >}}\n\n   d\n",
        "- a\n{{ if b }}\n  ```sh\n  c\n  ```\n{{ end }}\n- d\n",
    ] {
        assert_eq!(formatted(list), list);
        let page = format!("* x\n\n# b\n\n{list}\n# c\n\n*d*\n");
        assert_eq!(
            formatted(&page),
            format!("- x\n\n# b\n\n{list}\n# c\n\n_d_\n")
        );
    }
}

#[test]
fn text_directly_below_a_template_tag_of_a_list_item_or_quote_stays_there() {
    for source in [
        "1. a\n\n   {{< b >}}\nc\nd\n\ne\n",
        "- a\n\n  {{< /b >}}\n<br />\n\n- c\n",
        "- a\n- {{< b >}}\nc\n",
        "> - a\n>   {{< b >}}\n> c\n",
        "> a\n> {{< b >}}\nc\n",
    ] {
        assert_eq!(formatted(source), source);
    }
}

#[test]
fn other_lists_beside_template_tags_are_formatted() {
    for (source, expected) in [
        (
            "* a\n{% if b %}\n* c\n{% endif %}\n* d\n",
            "- a\n{% if b %}\n- c\n{% endif %}\n- d\n",
        ),
        (
            "* a\n  * b\n{% if b %}\n* c\n",
            "- a\n  - b\n{% if b %}\n- c\n",
        ),
        (
            "{% if b %}\n  * a\n{% endif %}\n",
            "{% if b %}\n- a\n{% endif %}\n",
        ),
        ("* a\n\n{% if b %}\n\n*c*\n", "- a\n\n{% if b %}\n\n_c_\n"),
    ] {
        assert_eq!(formatted(source), expected);
    }
}
