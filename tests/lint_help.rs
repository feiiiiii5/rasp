use std::process::Command;

#[test]
fn lint_help_lists_the_flags_rasp_adds_to_ruff() {
    let dir = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    std::fs::create_dir_all(dir.path().join(".git")).unwrap_or_else(|error| panic!("{error}"));
    std::fs::write(dir.path().join("app.py"), "import os\n")
        .unwrap_or_else(|error| panic!("{error}"));
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["lint", "--help"])
        .current_dir(dir.path())
        .env("NO_COLOR", "1")
        .output()
        .unwrap_or_else(|error| panic!("{error}"));
    let help = String::from_utf8_lossy(&output.stdout);
    assert!(help.contains("--explain <RULE>"), "{help}");
    assert!(help.contains("--online"), "{help}");
    assert_eq!(output.status.code(), Some(0), "{help}");
}
