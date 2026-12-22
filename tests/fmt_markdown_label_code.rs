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
        "{source:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    std::fs::read_to_string(&path).unwrap()
}

#[test]
fn code_and_tags_in_a_link_label_inside_bold_text_stay() {
    for text in [
        "**[`_a`][]**",
        "**[`_a`]**",
        "**[`a_`][x]**",
        "_[`*a`][] b_",
        "**[a `_b` c][x] d**",
        "**[<b title=\"_a\">][x]**",
        "~~[`_a`][]~~",
    ] {
        let source = format!("{text}\n\n[`_a`]: https://a.b\n[x]: https://a.b\n");
        assert_eq!(formatted(&source), source);
    }
}
