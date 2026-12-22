use std::process::Command;

fn formatted(source: &str) -> String {
    formatted_with(None, source)
}

fn formatted_with(config: Option<(&str, &str)>, source: &str) -> String {
    let project = tempfile::tempdir().unwrap();
    let docs = project.path().join("docs");
    std::fs::create_dir_all(&docs).unwrap();
    if let Some((name, text)) = config {
        std::fs::write(project.path().join(name), text).unwrap();
    }
    let path = docs.join("a.md");
    std::fs::write(&path, source).unwrap();
    let mut runs = Vec::new();
    for _ in 0..2 {
        let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
            .args(["fmt", "--no-cache", "docs/a.md"])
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
fn a_definition_keeps_the_blocks_inside_it() {
    for definition in [
        "term\n: def\n  more\n\n  - a\n  - b\n\n  text\n",
        "term\n: def\n\n  second\n",
        "term\n\n:   def\n\n    second\n\n        code\n",
        "term\n: def\n\n  ```go\n  x  := 1\n  ```\n",
        "term\n: one\n: two\n\n  > quote\n\n  | a | b |\n  |---|---|\n",
        "term\n: def\n\n  second\n\nother\n: def\n\n  third\n",
    ] {
        assert_eq!(formatted(definition), definition);
        let page = format!("* a\n\n# b\n\n{definition}\n* c\n");
        assert_eq!(
            formatted(&page),
            format!("- a\n\n# b\n\n{definition}\n- c\n")
        );
    }
}

#[test]
fn a_definition_in_a_list_item_or_a_quote_keeps_the_blocks_inside_it() {
    for source in [
        "- term\n  : def\n\n    second\n\n  text\n\n- b\n",
        "> term\n> : def\n>\n>   second\n",
        "- [x] term\n  : def\n\n    second\n\n- [ ] b\n",
    ] {
        assert_eq!(formatted(source), source);
    }
}

#[test]
fn a_definition_moves_with_its_list_item_or_quote() {
    for (source, expected) in [
        (
            "*   term\n    : def\n\n          code\n\n      second  \n      line\n\n    end\n",
            "- term\n  : def\n\n        code\n\n    second  \n    line\n\n  end\n",
        ),
        (
            ">term\n>: def\n>\n>  second\n",
            "> term\n> : def\n>\n>   second\n",
        ),
    ] {
        assert_eq!(formatted(source), expected);
    }
}

#[test]
fn a_list_directly_below_a_definition_stays() {
    for source in [
        "term\n: def\n  * a\n  * b\n",
        "term\n: def\n  * a\n\nother\n: def\n  * b\n",
    ] {
        assert_eq!(formatted(source), source);
    }
}

#[test]
fn text_beside_a_definition_is_formatted_as_before() {
    for (source, expected) in [
        ("term\n: a *b*\n\n* c\n* d\n", "term\n: a _b_\n\n- c\n- d\n"),
        ("a: b\n:smile: c\n\n  *d*\n", "a: b\n:smile: c\n\n_d_\n"),
        (
            "term\n: def\n\n  *a*\n\n*b*\n",
            "term\n: def\n\n  *a*\n\n_b_\n",
        ),
    ] {
        assert_eq!(formatted(source), expected);
    }
}

#[test]
fn a_definition_in_an_item_that_needs_four_spaces_keeps_them() {
    let source = "- a\n\n    b\n    :   c\n\n        d\n\n    e\n\n- f\n";
    for config in [
        ("mkdocs.yml", "site_name: Demo\n"),
        (".prettierrc", "tabWidth: 4\n"),
    ] {
        assert_eq!(formatted_with(Some(config), source), source, "{config:?}");
    }
}
