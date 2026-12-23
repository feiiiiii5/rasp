#![cfg(feature = "js")]

use std::process::Command;

fn formatted(source: &str) -> String {
    let project = tempfile::tempdir().unwrap();
    let path = project.path().join("a.css");
    std::fs::write(&path, source).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "--no-cache", "a.css"])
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
fn an_escaped_dot_or_hash_indents_the_arguments_of_a_broken_pseudo_class() {
    let argument = ":where(.navigation-menu-with-a-much-longer-name)[data-viewport=\"false\"] *";
    for name in [".mt-1\\.5", ".a\\#b", "#a\\.b", "a\\.b"] {
        let expected = format!("{name}:is(\n    {argument}\n  ) {{\n  a: b;\n}}\n");
        assert_eq!(
            formatted(&format!("{name}:is({argument}) {{ a: b; }}\n")),
            expected
        );
        assert_eq!(formatted(&expected), expected, "second run");
    }
}

#[test]
fn another_escaped_character_is_part_of_the_name() {
    let argument = ":where(.navigation-menu-with-a-much-longer-name)[data-viewport=\"false\"] *";
    for name in [".sm\\:mt-1", ".w-1\\/2", ".w-\\[2px\\]"] {
        assert_eq!(
            formatted(&format!("{name}:is({argument}) {{ a: b; }}\n")),
            format!("{name}:is(\n  {argument}\n) {{\n  a: b;\n}}\n")
        );
    }
}
