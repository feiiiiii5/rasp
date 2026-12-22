use std::process::Command;

fn fixed(source: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.js");
    std::fs::write(&path, source).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["lint", "--fix", "a.js"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.code() == Some(0), "{text}");
    std::fs::read_to_string(path).unwrap()
}

#[test]
fn a_regex_test_on_a_value_of_unknown_type_stays() {
    let source = "export const a = (event) => /^touch/.test(event.type);
export const b = (id) => /-guid$/.test(id);
export const c = () => /^a/.test(document.title.trim());
";
    assert_eq!(fixed(source), source);
}

#[test]
fn a_regex_test_on_a_string_is_replaced() {
    assert_eq!(
        fixed("export const a = (id) => /^touch/.test(`${id}`);\n"),
        "export const a = (id) => `${id}`.startsWith('touch');\n"
    );
}
