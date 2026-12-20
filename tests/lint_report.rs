use std::path::Path;
use std::process::Command;

fn project(files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let status = Command::new("git")
        .args(["init", "-q"])
        .current_dir(dir.path())
        .status()
        .unwrap();
    assert!(status.success());
    for (rel, text) in files {
        std::fs::write(dir.path().join(rel), text).unwrap();
    }
    dir
}

fn lint(root: &Path, args: &[&str]) -> (String, Option<i32>) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_rasp"));
    _ = command
        .arg("lint")
        .args(args)
        .current_dir(root)
        .env("NO_COLOR", "1")
        .env("RASP_NO_CACHE", "1");
    for key in [
        "RASP_LINT_JSON",
        "GITHUB_ACTIONS",
        "CLAUDECODE",
        "AI_AGENT",
        "CLAUDE_CODE_ENTRYPOINT",
    ] {
        _ = command.env_remove(key);
    }
    let output = command.output().unwrap();
    (
        format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        ),
        output.status.code(),
    )
}

fn one_report(text: &str, rule: &str) {
    assert!(text.contains(rule), "{text}");
    assert_eq!(
        text.lines()
            .filter(|line| line.starts_with("Linted "))
            .count(),
        1,
        "one timing line: {text}"
    );
}

#[test]
fn scripts_alone_get_rasp_s_report() {
    let dir = project(&[("a.js", "debugger;\n")]);
    for args in [&[][..], &["."], &["a.js"]] {
        let (text, _) = lint(dir.path(), args);
        one_report(&text, "oxlint/eslint/no-debugger");
        assert!(!text.contains("Found 1 warning"), "{args:?} {text}");
        assert!(!text.contains("Finished in"), "{args:?} {text}");
    }
}

#[test]
fn python_alone_gets_rasp_s_report() {
    let dir = project(&[("app.py", "import os\n")]);
    for args in [&[][..], &["."], &["app.py"]] {
        let (text, code) = lint(dir.path(), args);
        one_report(&text, "ruff/F401");
        assert!(!text.contains("Found 1 error"), "{args:?} {text}");
        assert_eq!(code, Some(1), "{args:?} {text}");
    }
}

#[test]
fn an_engine_s_own_format_flag_keeps_its_own_output() {
    let scripts = project(&[("a.js", "debugger;\n")]);
    let (text, _) = lint(scripts.path(), &["--format", "default"]);
    assert!(text.contains("eslint(no-debugger)"), "{text}");
    assert!(text.contains("Finished in"), "{text}");

    let python = project(&[("app.py", "import os\n")]);
    let (text, code) = lint(python.path(), &["--output-format", "full"]);
    assert!(text.contains("F401 [*]"), "{text}");
    assert!(text.contains("Found 1 error"), "{text}");
    assert_eq!(code, Some(1));
}
