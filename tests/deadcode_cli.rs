use std::process::Command;

#[test]
fn a_project_without_supported_languages_has_nothing_to_report() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("README.md"), "# docs only\n").unwrap();
    std::fs::write(dir.path().join("config.yml"), "key: value\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["deadcode", "--reporter", "json"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "{}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("nothing to analyze"));
}
