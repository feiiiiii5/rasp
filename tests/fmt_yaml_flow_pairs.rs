use std::process::{Command, Output};

fn fmt(root: &std::path::Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "."])
        .current_dir(root)
        .env("RASP_NO_CACHE", "1")
        .output()
        .unwrap()
}

fn formatted(text: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".git")).unwrap();
    let path = dir.path().join("a.yaml");
    std::fs::write(&path, text).unwrap();
    let output = fmt(dir.path());
    assert_eq!(output.status.code(), Some(0), "{text}{output:?}");
    std::fs::read_to_string(path).unwrap()
}

#[test]
fn a_flow_pair_keeps_every_entry_of_its_value() {
    for (text, want) in [
        ("x: [a: {b: 1, c: 2}]\n", "x: [a: { b: 1, c: 2 }]\n"),
        (
            "x: [a: {b: 1, c: 2}, d: 3, e]\n",
            "x: [a: { b: 1, c: 2 }, d: 3, e]\n",
        ),
        (
            "x: [{a: 1, b: 2}, c: {d: 3, e: 4}]\n",
            "x: [{ a: 1, b: 2 }, c: { d: 3, e: 4 }]\n",
        ),
        (
            "x: [a: {b: [c: {d: 1, e: 2}], f: 3}]\n",
            "x: [a: { b: [c: { d: 1, e: 2 }], f: 3 }]\n",
        ),
        (
            "on_error: [log: {format: \"%s\", args: [\"x\", \"y\"]}]\n",
            "on_error: [log: { format: \"%s\", args: [\"x\", \"y\"] }]\n",
        ),
    ] {
        assert_eq!(formatted(text), want);
    }
}

fn values(depth: usize) -> Vec<String> {
    let mut found = vec!["1".to_owned(), "\"q\"".to_owned()];
    if depth == 0 {
        return found;
    }
    let inner = values(depth - 1);
    for (at, value) in inner.iter().enumerate() {
        let next = &inner[(at + 1) % inner.len()];
        found.extend([
            format!("[a: {value}]"),
            format!("[a: {value}, b: {next}]"),
            format!("[{value}, c: {next}, d]"),
            format!("{{a: {value}, b: {next}}}"),
            format!("[? a : {value}, b: {next}]"),
        ]);
    }
    found
}

#[test]
fn nested_flow_values_mean_the_same_after_formatting() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".git")).unwrap();
    let path = dir.path().join("a.yaml");
    let values = values(3);
    let text = format!("- {}\n", values.join("\n- "));
    std::fs::write(&path, &text).unwrap();
    let output = fmt(dir.path());
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let after = std::fs::read_to_string(&path).unwrap();
    let read = |text: &str| -> Vec<serde_yaml_ng::Value> { serde_yaml_ng::from_str(text).unwrap() };
    for ((source, before), after) in values.iter().zip(read(&text)).zip(read(&after)) {
        assert_eq!(before, after, "{source}");
    }
}
