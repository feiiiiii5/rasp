use std::process::Command;

fn formatted(source: &str) -> String {
    let project = tempfile::tempdir().unwrap();
    let path = project.path().join("a.yaml");
    std::fs::write(&path, source).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "--no-cache", "a.yaml"])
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

const ITEMS: &str =
    "name: url, value: \"https://example.com/status/201\", first: bbbbb, second: ddddddddd";
const LINES: &str = "    name: url,\n    value: \"https://example.com/status/201\",\n    first: bbbbb,\n    second: ddddddddd,\n";

#[test]
fn a_long_flow_value_with_a_comment_opens_on_the_line_of_its_key() {
    for (source, expected) in [
        (
            format!("a: {{ {ITEMS} }} # x\nb: 1\n"),
            format!("a: {{\n{LINES}  }} # x\nb: 1\n"),
        ),
        (
            format!("a: &b {{ {ITEMS} }} # x\n"),
            format!("a: &b {{\n{LINES}  }} # x\n"),
        ),
        (
            "a: [aaaaaaaaaaaaaaaaaaaaaaa, bbbbbbbbbbbbbbbbbbbbbbbbbbbbb, cccccccccccccccccccccc] # x\n"
                .to_owned(),
            "a: [\n    aaaaaaaaaaaaaaaaaaaaaaa,\n    bbbbbbbbbbbbbbbbbbbbbbbbbbbbb,\n    cccccccccccccccccccccc,\n  ] # x\n"
                .to_owned(),
        ),
    ] {
        assert_eq!(formatted(&source), expected);
        assert_eq!(formatted(&expected), expected);
    }
}

#[test]
fn other_flow_values_keep_their_layout() {
    for (source, expected) in [
        (
            format!("a: {{ {ITEMS} }}\n"),
            format!("a:\n  {{\n{LINES}  }}\n"),
        ),
        (
            format!("a: {{ {ITEMS} }}\n# x\nb: 1\n"),
            format!("a:\n  {{\n{LINES}  }}\n# x\nb: 1\n"),
        ),
        ("a: [b, c] # x\n".to_owned(), "a: [b, c] # x\n".to_owned()),
        ("a: [] # x\n".to_owned(), "a: [] # x\n".to_owned()),
    ] {
        assert_eq!(formatted(&source), expected);
    }
}
