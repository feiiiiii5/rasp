use std::process::Command;

#[test]
fn lint_help_lists_the_flags_rasp_adds_to_ruff() {
    let output = run_in_python_repo(&["lint", "--help"]);
    let help = String::from_utf8_lossy(&output.stdout);
    assert!(help.contains("--explain <RULE>"), "{help}");
    assert!(help.contains("--online"), "{help}");
    assert_eq!(output.status.code(), Some(0), "{help}");
}

fn run_in_python_repo(args: &[&str]) -> std::process::Output {
    let dir = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    std::fs::create_dir_all(dir.path().join(".git")).unwrap_or_else(|error| panic!("{error}"));
    std::fs::write(dir.path().join("app.py"), "import os\n")
        .unwrap_or_else(|error| panic!("{error}"));
    Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(args)
        .current_dir(dir.path())
        .env("NO_COLOR", "1")
        .output()
        .unwrap_or_else(|error| panic!("{error}"))
}

#[test]
fn help_and_usage_errors_name_the_rasp_commands_not_ruffs() {
    for (command, usage) in [
        ("lint", "Usage: rasp lint [OPTIONS]"),
        ("fmt", "Usage: rasp fmt [OPTIONS]"),
    ] {
        let help = run_in_python_repo(&[command, "--help"]);
        let text = String::from_utf8_lossy(&help.stdout);
        assert!(text.contains(usage), "{command} --help: {text}");
        assert!(!text.contains("rasp check"), "{command} --help: {text}");
        assert!(!text.contains("rasp format"), "{command} --help: {text}");
        let error = run_in_python_repo(&[command, "--not-a-flag"]);
        let text = String::from_utf8_lossy(&error.stderr);
        assert!(text.contains(usage), "{command} --not-a-flag: {text}");
        assert_eq!(error.status.code(), Some(2), "{text}");
    }
}
