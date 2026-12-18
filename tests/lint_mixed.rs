use std::process::Command;

#[test]
fn python_and_javascript_lint_in_one_run() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    _ = Command::new("git")
        .args(["init", "-q"])
        .current_dir(&root)
        .status()
        .unwrap();
    std::fs::write(root.join("app.py"), "import os\n").unwrap();
    std::fs::write(root.join("index.js"), "debugger;\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["lint", "."])
        .current_dir(&root)
        .env_remove("GITHUB_ACTIONS")
        .output()
        .unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(!text.contains("logger"), "{text}");
    assert!(!text.contains("panicked"), "{text}");
    assert!(text.contains("F401"), "ruff ran: {text}");
    assert!(text.contains("no-debugger"), "oxlint ran: {text}");
    assert_eq!(output.status.code(), Some(1), "{text}");
}

#[cfg(unix)]
#[test]
fn a_failing_engine_does_not_hide_the_others() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    _ = Command::new("git")
        .args(["init", "-q"])
        .current_dir(&root)
        .status()
        .unwrap();
    std::fs::write(root.join("app.py"), "import os\n").unwrap();
    std::fs::write(root.join("Dockerfile"), "FROM alpine\n").unwrap();
    let broken = root.join("broken-hadolint");
    std::fs::write(&broken, "#!/bin/sh\necho 'config is invalid' >&2\nexit 1\n").unwrap();
    std::fs::set_permissions(&broken, std::fs::Permissions::from_mode(0o755)).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["lint", "."])
        .current_dir(&root)
        .env_remove("GITHUB_ACTIONS")
        .env("RASP_HADOLINT", &broken)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stdout.contains("F401"), "ruff still ran: {stdout}{stderr}");
    assert!(
        stderr.contains("hadolint failed: config is invalid"),
        "{stderr}"
    );
    assert_eq!(output.status.code(), Some(2), "{stdout}{stderr}");
}

#[cfg(unix)]
#[test]
fn a_missing_java_runtime_skips_jvm_engines_with_one_warning() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    _ = Command::new("git")
        .args(["init", "-q"])
        .current_dir(&root)
        .status()
        .unwrap();
    std::fs::write(root.join("app.py"), "import os\n").unwrap();
    std::fs::write(root.join("App.java"), "class App {}\n").unwrap();
    std::fs::write(root.join("app.kt"), "fun main() {}\n").unwrap();
    let tools = tempfile::tempdir().unwrap();
    let bin = tools.path().join("bin");
    let home = tools.path().join("jdk");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::create_dir_all(&home).unwrap();
    let java = bin.join("java");
    std::fs::write(
        &java,
        "#!/bin/sh\necho 'Unable to locate a Java Runtime.' >&2\nexit 1\n",
    )
    .unwrap();
    std::fs::set_permissions(&java, std::fs::Permissions::from_mode(0o755)).unwrap();
    let jar = tools.path().join("tool.jar");
    std::fs::write(&jar, "").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["lint", "."])
        .current_dir(&root)
        .env_remove("GITHUB_ACTIONS")
        .env_remove("RASP_JAVA")
        .env("PATH", &bin)
        .env("JAVA_HOME", &home)
        .env("RASP_CHECKSTYLE", &jar)
        .env("RASP_PMD", &jar)
        .env("RASP_KTLINT", &jar)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stdout.contains("F401"), "ruff still ran: {stdout}{stderr}");
    assert!(!stderr.contains("Unable to locate"), "{stderr}");
    assert!(!stdout.contains("Checked 2 files"), "{stdout}");
    assert_eq!(
        stderr.matches("is not installed").count(),
        1,
        "one warning: {stderr}"
    );
    assert!(
        stderr.contains(
            "warning: Java is not installed, so Java and Kotlin files were not linted; install a JDK or set JAVA_HOME or RASP_JAVA"
        ),
        "{stderr}"
    );
    assert_eq!(output.status.code(), Some(1), "{stdout}{stderr}");
}
