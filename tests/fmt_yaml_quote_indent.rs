use std::process::Command;

fn formatted(name: &str, text: &str) -> (Option<i32>, String) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".git")).unwrap();
    let path = dir.path().join(name);
    std::fs::write(&path, text).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "."])
        .current_dir(dir.path())
        .env("RASP_NO_CACHE", "1")
        .output()
        .unwrap();
    (output.status.code(), std::fs::read_to_string(path).unwrap())
}

#[test]
fn quoted_values_that_continue_in_the_first_column_are_formatted() {
    let (code, text) = formatted(
        ".clang-tidy",
        "---\nChecks: '\n  -*,\n  bugprone-*,\n'\nWarningsAsErrors:   '*'\n",
    );
    assert_eq!(code, Some(0), "{text}");
    let read: serde_json::Value = serde_yaml_ng::from_str(&text).unwrap();
    assert_eq!(read["Checks"], " -*, bugprone-*, ", "{text}");
    assert_eq!(read["WarningsAsErrors"], "*", "{text}");
    assert_eq!(formatted(".clang-tidy", &text), (Some(0), text.clone()));
}

#[test]
fn a_quote_that_never_closes_is_still_an_error() {
    let text = "a: 'x\nb: 1\n";
    assert_eq!(formatted("broken.yml", text), (Some(2), text.to_owned()));
}
