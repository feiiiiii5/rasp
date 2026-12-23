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
fn a_template_tag_directly_below_the_front_matter_stays_there() {
    for tag in [
        "{{% content \"C.md\" %}}",
        "{{< x >}}",
        "{{ x }}",
        "{% include \"C.md\" %}",
    ] {
        let direct = format!("---\na: 1\n---\n{tag}\n");
        assert_eq!(formatted(&direct), direct);
        let more = format!("---\na: 1\n---\n{tag}\n\nText\n");
        assert_eq!(formatted(&more), more);
        let text = format!("---\na: 1\n---\n{tag}\nText\n");
        assert_eq!(formatted(&text), text);
        let apart = format!("---\na: 1\n---\n\n{tag}\n");
        assert_eq!(formatted(&apart), apart);
    }
}

#[test]
fn other_content_below_the_front_matter_gets_a_blank_line() {
    for content in ["Text", "# Title", "- a", "Text {{ x }}", "<div></div>"] {
        assert_eq!(
            formatted(&format!("---\na: 1\n---\n{content}\n")),
            format!("---\na: 1\n---\n\n{content}\n")
        );
    }
}
