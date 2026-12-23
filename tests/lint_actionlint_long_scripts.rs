use std::fmt::Write as _;
use std::process::Command;

#[test]
fn a_very_long_script_does_not_stop_actionlint() {
    let project = tempfile::tempdir().unwrap();
    let workflows = project.path().join(".github/workflows");
    std::fs::create_dir_all(&workflows).unwrap();
    let mut long = String::from(
        "on: push\njobs:\n  a:\n    runs-on: ubuntu-oldest\n    steps:\n      - run: |\n",
    );
    for _ in 0..1100 {
        writeln!(long, "          echo {}", "a".repeat(60)).unwrap();
    }
    std::fs::write(workflows.join("long.yml"), long).unwrap();
    std::fs::write(
        workflows.join("short.yml"),
        "on: push\njobs:\n  a:\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo $A\n",
    )
    .unwrap();
    std::fs::write(project.path().join("rasp.toml"), "[limits]\ntimeout = 60\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["lint", "--output-format", "json"])
        .current_dir(project.path())
        .env_remove("GITHUB_ACTIONS")
        .output()
        .unwrap();
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let found: Vec<(&str, &str)> = report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|found| {
            (
                found["path"].as_str().unwrap(),
                found["rule"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        found,
        [
            (".github/workflows/long.yml", "actionlint/runner-label"),
            (".github/workflows/short.yml", "actionlint/shellcheck"),
        ],
        "{report}"
    );
    let failed = report["failed"].as_array().unwrap();
    assert_eq!(failed.len(), 1, "{report}");
    let message = failed[0]["message"].as_str().unwrap();
    assert!(
        message.starts_with("actionlint could not lint .github/workflows/long.yml: ")
            && message.contains("too long for ShellCheck"),
        "{report}"
    );
}

fn lint(files: &[(&str, &str)]) -> (Vec<(String, String)>, usize) {
    let project = tempfile::tempdir().unwrap();
    let workflows = project.path().join(".github/workflows");
    std::fs::create_dir_all(&workflows).unwrap();
    for (name, text) in files {
        std::fs::write(workflows.join(name), text).unwrap();
    }
    std::fs::write(project.path().join("rasp.toml"), "[limits]\ntimeout = 20\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["lint", "--output-format", "json"])
        .current_dir(project.path())
        .env_remove("GITHUB_ACTIONS")
        .output()
        .unwrap();
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let found = report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|found| {
            let text = |key: &str| found[key].as_str().unwrap().replace('\\', "/");
            (text("path"), text("rule"))
        })
        .collect();
    let long = report["failed"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|failed| {
            failed["message"]
                .as_str()
                .unwrap()
                .contains("too long for ShellCheck")
        })
        .count();
    (found, long)
}

fn workflow(top: &str, job: &str, step: &str) -> String {
    let lines = "          print(1)\n".repeat(8000);
    format!(
        "on: push\n{top}jobs:\n  a:\n    runs-on: ubuntu-latest\n{job}    steps:\n      - run: echo $A\n        shell: bash\n      - {step}run: |\n{lines}"
    )
}

#[test]
fn a_very_long_script_for_another_shell_keeps_shellcheck_on() {
    let python = "defaults:\n  run:\n    shell: python\n";
    let nested = "    defaults:\n      run:\n        shell: pwsh\n";
    let found = [(
        ".github/workflows/a.yml".to_owned(),
        "actionlint/shellcheck".to_owned(),
    )];
    for text in [
        workflow("", "", "shell: python\n        "),
        workflow(python, "", ""),
        workflow("defaults:\n  run:\n    shell: bash\n", nested, ""),
    ] {
        let (shown, long) = lint(&[("a.yml", &text)]);
        assert_eq!((shown.as_slice(), long), (&found[..], 0));
    }
    for text in [
        workflow(python, "", "shell: bash -e {0}\n        "),
        workflow("", "", "env:\n          A: 1\n          A: 2\n        "),
        format!("\u{feff}{}", workflow("", "", "")),
        format!("{}---\na: 1\n", workflow("", "", "")),
    ] {
        let (shown, long) = lint(&[("a.yml", &text)]);
        assert_eq!(long, 1, "{shown:?}");
    }
}
