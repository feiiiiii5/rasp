use std::process::Command;

const WORKFLOW: &str = "on: push\njobs:\n  a:\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo ${{ nothing }}\n";

fn paths(ignore: &[(&str, &str)]) -> Vec<String> {
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    let git = Command::new("git")
        .args(["init", "-q"])
        .current_dir(root)
        .status()
        .unwrap();
    assert!(git.success());
    std::fs::create_dir_all(root.join(".github/workflows")).unwrap();
    std::fs::write(root.join(".github/workflows/ci.yml"), WORKFLOW).unwrap();
    std::fs::write(root.join("ignored.sh"), "echo $1\n").unwrap();
    for (name, text) in ignore {
        std::fs::write(root.join(name), text).unwrap();
    }
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["lint", "--output-format", "json"])
        .env("RASP_CACHE_DIR", root.join("cache"))
        .current_dir(root)
        .output()
        .unwrap();
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|found| found["path"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn workflows_are_linted_when_git_ignores_hidden_files() {
    assert_eq!(
        paths(&[(".gitignore", ".*\nignored.sh\n")]),
        [".github/workflows/ci.yml"]
    );
}

#[test]
fn workflows_in_an_ignore_file_are_left_out() {
    assert_eq!(
        paths(&[(".gitignore", "ignored.sh\n"), (".ignore", ".github\n")]),
        [""; 0]
    );
}
