use std::path::Path;
use std::process::Command;

fn project() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    _ = Command::new("git")
        .args(["init", "-q"])
        .current_dir(root)
        .status()
        .unwrap();
    std::fs::create_dir_all(root.join("sub")).unwrap();
    std::fs::write(root.join("sub/app.py"), "import os\n").unwrap();
    std::fs::write(root.join("main.py"), "import sys\n").unwrap();
    std::fs::create_dir_all(root.join("web")).unwrap();
    std::fs::write(root.join("web/index.js"), "debugger;\n").unwrap();
    std::fs::write(root.join("notes.txt"), "hello\n").unwrap();
    std::fs::write(
        root.join("run.sh"),
        "#!/bin/sh\ncase \"$1\" in\n  start) echo started ;;\nesac\n",
    )
    .unwrap();
    std::fs::write(
        root.join("action.yml"),
        "name: demo\nruns:\n  using: composite\n  steps: []\n",
    )
    .unwrap();
    dir
}

fn run(root: &Path, command: &str, args: &[&str]) -> (String, Option<i32>) {
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .arg(command)
        .args(args)
        .current_dir(root)
        .env_remove("GITHUB_ACTIONS")
        .env("NO_COLOR", "1")
        .output()
        .unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
    .replace('\\', "/");
    (text, output.status.code())
}

fn assert_not_parsed_as_python(text: &str) {
    assert!(!text.contains("invalid-syntax"), "{text}");
    assert!(!text.contains("SyntaxError"), "{text}");
    assert!(!text.contains("panicked"), "{text}");
}

#[test]
fn a_yaml_file_alone_is_not_sent_to_ruff() {
    let dir = project();
    let (text, code) = run(dir.path(), "lint", &["action.yml"]);
    assert_not_parsed_as_python(&text);
    assert_eq!(code, Some(0), "{text}");
}

#[test]
fn a_directory_still_expands_to_its_python_files() {
    let dir = project();
    let (text, code) = run(dir.path(), "lint", &["sub"]);
    assert!(text.contains("F401"), "{text}");
    assert!(text.contains("app.py"), "{text}");
    assert_eq!(code, Some(1), "{text}");
}

#[test]
fn a_directory_with_a_shell_file_lints_only_python_with_ruff() {
    let dir = project();
    let (text, _) = run(dir.path(), "lint", &["sub", "run.sh"]);
    assert_not_parsed_as_python(&text);
    assert!(text.contains("F401"), "{text}");
    assert!(text.contains("app.py"), "{text}");
}

#[test]
fn a_directory_with_a_yaml_file_lints_only_python_with_ruff() {
    let dir = project();
    let (text, code) = run(dir.path(), "lint", &["sub", "action.yml"]);
    assert_not_parsed_as_python(&text);
    assert!(text.contains("F401"), "{text}");
    assert_eq!(code, Some(1), "{text}");
}

#[test]
fn a_python_file_with_a_yaml_file_lints_the_python_file() {
    let dir = project();
    let (text, code) = run(dir.path(), "lint", &["main.py", "action.yml"]);
    assert_not_parsed_as_python(&text);
    assert!(text.contains("main.py"), "{text}");
    assert!(!text.contains("app.py"), "{text}");
    assert_eq!(code, Some(1), "{text}");
}

#[test]
fn python_files_alone_are_linted() {
    let dir = project();
    let (text, code) = run(dir.path(), "lint", &["main.py", "sub/app.py"]);
    assert!(text.contains("main.py"), "{text}");
    assert!(text.contains("app.py"), "{text}");
    assert_eq!(code, Some(1), "{text}");
}

#[test]
fn a_text_file_alone_is_not_sent_to_ruff() {
    let dir = project();
    let (text, code) = run(dir.path(), "lint", &["notes.txt"]);
    assert!(!text.contains("F821"), "{text}");
    assert_eq!(code, Some(0), "{text}");
}

#[test]
fn a_script_directory_with_a_yaml_file_still_runs_oxlint() {
    let dir = project();
    let (text, code) = run(dir.path(), "lint", &["web", "action.yml"]);
    assert_not_parsed_as_python(&text);
    assert!(text.contains("no-debugger"), "{text}");
    assert!(!text.contains("No files found"), "{text}");
    assert_eq!(code, Some(0), "{text}");
}

#[test]
fn a_missing_path_is_still_reported() {
    let dir = project();
    let (text, code) = run(dir.path(), "lint", &["sub", "missing.txt"]);
    assert!(text.contains("missing.txt"), "{text}");
    assert_ne!(code, Some(0), "{text}");
}

fn scripts(root: &Path, body: &str) {
    std::fs::create_dir_all(root.join("bin")).unwrap();
    for (name, shebang) in [
        ("manage", "#!/usr/bin/env python3"),
        ("serve", "#!/usr/bin/python -u"),
        ("worker", "#!/usr/bin/env -S python3 -u"),
    ] {
        std::fs::write(root.join("bin").join(name), format!("{shebang}\n{body}")).unwrap();
    }
    std::fs::write(
        root.join("bin/deploy"),
        "#!/bin/sh\ncase \"$1\" in\n  start) echo started ;;\nesac\n",
    )
    .unwrap();
}

#[test]
fn lint_keeps_scripts_with_a_python_shebang_and_drops_others() {
    let dir = project();
    scripts(dir.path(), "import os\n");
    let args = ["bin/manage", "bin/serve", "bin/worker", "bin/deploy"];
    let (text, code) = run(dir.path(), "lint", &args);
    assert_not_parsed_as_python(&text);
    for name in ["bin/manage", "bin/serve", "bin/worker"] {
        assert!(text.contains(name), "{name}: {text}");
    }
    assert_eq!(text.matches("F401").count(), 3, "{text}");
    assert_eq!(code, Some(1), "{text}");
}

#[test]
fn lint_drops_a_script_with_a_shell_shebang() {
    let dir = project();
    scripts(dir.path(), "import os\n");
    let (text, code) = run(dir.path(), "lint", &["bin/deploy"]);
    assert_not_parsed_as_python(&text);
    assert_eq!(code, Some(0), "{text}");
}

#[test]
fn fmt_keeps_scripts_with_a_python_shebang_and_drops_others() {
    let dir = project();
    scripts(dir.path(), "x  =  1\n");
    let args = [
        "--check",
        "bin/manage",
        "bin/serve",
        "bin/worker",
        "bin/deploy",
    ];
    let (text, code) = run(dir.path(), "fmt", &args);
    assert_not_parsed_as_python(&text);
    for name in ["bin/manage", "bin/serve", "bin/worker"] {
        assert!(text.contains(name), "{name}: {text}");
    }
    assert!(!text.contains("bin/deploy"), "{text}");
    assert_eq!(code, Some(1), "{text}");
}

#[test]
fn a_missing_path_fails_before_any_linter_reports() {
    let dir = project();
    for args in [
        &["--select", "E,F,I", "missing"][..],
        &["--fix", "missing"][..],
        &["main.py", "missing"][..],
    ] {
        let (text, code) = run(dir.path(), "lint", args);
        assert_eq!(code, Some(2), "{args:?}: {text}");
        assert!(text.contains("no such path missing"), "{args:?}: {text}");
        assert!(!text.contains("no problems"), "{args:?}: {text}");
        assert!(!text.contains("Checked"), "{args:?}: {text}");
    }
}

#[cfg(unix)]
fn recording_hadolint(root: &Path) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt as _;
    let path = root.join("hadolint-spy");
    std::fs::write(
        &path,
        "#!/bin/sh\necho ran >> \"$(dirname \"$0\")/hadolint-ran\"\necho '[]'\n",
    )
    .unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

#[cfg(unix)]
#[test]
fn flags_without_a_value_do_not_hide_the_files_after_them() {
    for flags in [
        &["--force-exclude"][..],
        &["--respect-gitignore"],
        &["--no-respect-gitignore"],
        &["--fix-only"],
        &["--diff"],
        &["-q"],
        &["-n"],
        &["--force-exclude", "--select", "F401"],
    ] {
        let dir = project();
        std::fs::write(dir.path().join("Dockerfile"), "FROM alpine\n").unwrap();
        let spy = recording_hadolint(dir.path());
        let mut args = flags.to_vec();
        args.push("main.py");
        let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
            .arg("lint")
            .args(&args)
            .current_dir(dir.path())
            .env_remove("GITHUB_ACTIONS")
            .env("NO_COLOR", "1")
            .env("RASP_HADOLINT", &spy)
            .output()
            .unwrap();
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(
            !dir.path().join("hadolint-ran").exists(),
            "{flags:?} linted the whole repository: {text}"
        );
        assert!(!text.contains("web/index.js"), "{flags:?}: {text}");
        assert!(!text.contains("sub/app.py"), "{flags:?}: {text}");
    }
}

#[cfg(unix)]
#[test]
fn a_flag_value_is_not_taken_for_a_file() {
    let dir = project();
    std::fs::write(dir.path().join("Dockerfile"), "FROM alpine\n").unwrap();
    let spy = recording_hadolint(dir.path());
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["lint", "--select", "Dockerfile", "main.py"])
        .current_dir(dir.path())
        .env_remove("GITHUB_ACTIONS")
        .env("RASP_HADOLINT", &spy)
        .output()
        .unwrap();
    assert!(!dir.path().join("hadolint-ran").exists(), "{output:?}");
}

#[cfg(unix)]
#[test]
fn deny_warnings_before_one_shell_file_lints_only_that_file() {
    for flags in [&[][..], &["--deny-warnings"]] {
        let dir = project();
        std::fs::write(dir.path().join("Dockerfile"), "FROM alpine\n").unwrap();
        std::fs::write(dir.path().join("clean.sh"), "#!/bin/sh\nset -eu\ncd $1\n").unwrap();
        let spy = recording_hadolint(dir.path());
        let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
            .arg("lint")
            .args(flags)
            .arg("clean.sh")
            .current_dir(dir.path())
            .env_remove("GITHUB_ACTIONS")
            .env("NO_COLOR", "1")
            .env("RASP_HADOLINT", &spy)
            .output()
            .unwrap();
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(text.contains("shellcheck/SC2086"), "{flags:?}: {text}");
        assert!(text.contains("Linted 1 file"), "{flags:?}: {text}");
        assert!(
            !text.contains("No files found to lint"),
            "{flags:?}: {text}"
        );
        assert!(!text.contains("web/index.js"), "{flags:?}: {text}");
        assert!(!text.contains("sub/app.py"), "{flags:?}: {text}");
        assert!(
            !dir.path().join("hadolint-ran").exists(),
            "{flags:?} linted the whole repository: {text}"
        );
    }
}

#[test]
fn a_file_mapped_with_extension_is_linted_and_formatted_when_named() {
    let dir = project();
    std::fs::write(dir.path().join("cell.ipy"), "import os\nx=1\n").unwrap();
    let (alone, code) = run(dir.path(), "lint", &["cell.ipy"]);
    assert_eq!(code, Some(0), "{alone}");
    let (linted, code) = run(
        dir.path(),
        "lint",
        &["--extension", "ipy:python", "cell.ipy"],
    );
    assert!(linted.contains("ruff/F401"), "{linted}");
    assert_eq!(code, Some(1), "{linted}");
    let (formatted, code) = run(
        dir.path(),
        "fmt",
        &["--check", "--extension", "ipy:python", "cell.ipy"],
    );
    assert!(formatted.contains("cell.ipy"), "{formatted}");
    assert_eq!(code, Some(1), "{formatted}");
}

#[test]
fn a_ruff_config_named_on_the_command_line_is_checked() {
    let dir = project();
    std::fs::write(
        dir.path().join("pyproject.toml"),
        "[project]\nname = \"x\"\nversion = \"1\"\nlicense = { file = 3 }\n\n[tool.ruff.lint]\nselect = [\"RUF\"]\n",
    )
    .unwrap();
    let (text, code) = run(dir.path(), "lint", &["pyproject.toml"]);
    assert!(text.contains("ruff/RUF200"), "{text}");
    assert_eq!(code, Some(1), "{text}");
    let (text, code) = run(dir.path(), "fmt", &["--check", "pyproject.toml"]);
    assert_eq!(code, Some(0), "{text}");
}

#[test]
fn a_pyw_file_named_on_the_command_line_is_python() {
    let dir = project();
    let script = dir.path().join("window.pyw");
    std::fs::write(&script, "import os\nx  =  1\n").unwrap();
    let (text, code) = run(dir.path(), "lint", &["window.pyw"]);
    assert!(text.contains("ruff/F401"), "{text}");
    assert_eq!(code, Some(1), "{text}");
    let (text, code) = run(dir.path(), "fmt", &["window.pyw"]);
    assert_eq!(code, Some(0), "{text}");
    assert_eq!(
        std::fs::read_to_string(script).unwrap(),
        "import os\n\nx = 1\n"
    );
}
