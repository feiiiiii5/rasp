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
    assert_eq!(output.status.code(), Some(1), "{stdout}{stderr}");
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

#[test]
#[cfg(unix)]
fn external_engines_and_oxlint_run_in_one_process() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    _ = Command::new("git")
        .args(["init", "-q"])
        .current_dir(&root)
        .status()
        .unwrap();
    std::fs::write(root.join("index.js"), "debugger;\n").unwrap();
    std::fs::write(root.join("Dockerfile"), "FROM alpine:3.20\n").unwrap();
    let clean = root.join("clean-hadolint");
    std::fs::write(&clean, "#!/bin/sh\necho '[]'\n").unwrap();
    std::fs::set_permissions(&clean, std::fs::Permissions::from_mode(0o755)).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["lint", "."])
        .current_dir(&root)
        .env_remove("GITHUB_ACTIONS")
        .env("RASP_HADOLINT", &clean)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stdout.contains("no-debugger"),
        "oxlint ran: {stdout}{stderr}"
    );
    assert_eq!(output.status.code(), Some(0), "{stdout}{stderr}");
}

#[cfg(unix)]
#[test]
fn engine_results_do_not_depend_on_lint_jobs() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    _ = Command::new("git")
        .args(["init", "-q"])
        .current_dir(&root)
        .status()
        .unwrap();
    std::fs::write(root.join("app.py"), "import os\n").unwrap();
    std::fs::write(root.join("index.js"), "debugger;\n").unwrap();
    std::fs::write(root.join("Dockerfile"), "FROM alpine\n").unwrap();
    std::fs::write(root.join("run.sh"), "#!/bin/sh\necho hi\n").unwrap();
    std::fs::create_dir_all(root.join(".github/workflows")).unwrap();
    std::fs::write(
        root.join(".github/workflows/ci.yml"),
        "on: push\njobs:\n  a:\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo hi\n",
    )
    .unwrap();
    let broken = |name: &str| {
        let path = root.join(format!("broken-{name}"));
        std::fs::write(
            &path,
            format!("#!/bin/sh\necho '{name} is broken' >&2\nexit 1\n"),
        )
        .unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    };
    let engines = [
        ("RASP_HADOLINT", broken("hadolint")),
        ("RASP_SHELLCHECK", broken("shellcheck")),
        ("RASP_ACTIONLINT", broken("actionlint")),
    ];
    let lint = |jobs: &str| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_rasp"));
        _ = command
            .args(["lint", "."])
            .current_dir(&root)
            .env_remove("GITHUB_ACTIONS")
            .env("RASP_LINT_JOBS", jobs);
        for (key, path) in &engines {
            _ = command.env(key, path);
        }
        let output = command.output().unwrap();
        (
            output.status.code(),
            String::from_utf8_lossy(&output.stdout).into_owned(),
            String::from_utf8_lossy(&output.stderr).into_owned(),
        )
    };
    let serial = lint("1");
    let (code, stdout, stderr) = &serial;
    assert_eq!(*code, Some(1), "{stdout}{stderr}");
    assert!(stdout.contains("F401"), "ruff ran: {stdout}{stderr}");
    assert!(
        stdout.contains("no-debugger"),
        "oxlint ran: {stdout}{stderr}"
    );
    for name in ["hadolint", "shellcheck", "actionlint"] {
        assert!(
            stderr.contains(&format!("warning: {name} could not run")),
            "{name}: {stderr}"
        );
    }
    let parallel = lint("3");
    let lines = |text: &str| {
        let is_duration = |word: &str| {
            let bare = word.trim_end_matches(['.', ',']);
            ["µs", "ms", "s"].iter().any(|unit| {
                bare.strip_suffix(unit).is_some_and(|number| {
                    !number.is_empty() && number.chars().all(|c| c.is_ascii_digit() || c == '.')
                })
            })
        };
        let mut lines: Vec<String> = text
            .lines()
            .map(|line| {
                line.split(' ')
                    .map(|word| if is_duration(word) { "<time>" } else { word })
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .collect();
        lines.sort();
        lines
    };
    assert_eq!(parallel.0, serial.0, "same exit code");
    assert_eq!(lines(&parallel.1), lines(&serial.1), "same findings");
    assert_eq!(parallel.2, serial.2, "same failures in the same order");
    let invalid = lint("abc");
    assert_eq!(invalid.0, serial.0, "same exit code");
    assert_eq!(lines(&invalid.1), lines(&serial.1), "same findings");
    assert_eq!(
        invalid.2.matches("warning: RASP_LINT_JOBS").count(),
        1,
        "one warning: {}",
        invalid.2
    );
    assert!(
        invalid
            .2
            .contains("RASP_LINT_JOBS must be a whole number above 0, not `abc`"),
        "{}",
        invalid.2
    );
}

#[cfg(unix)]
#[test]
fn a_tool_killed_by_a_signal_says_so() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    _ = Command::new("git")
        .args(["init", "-q"])
        .current_dir(&root)
        .status()
        .unwrap();
    std::fs::write(root.join("run.sh"), "#!/bin/sh\necho hi\n").unwrap();
    let killed = root.join("killed-shellcheck");
    std::fs::write(&killed, "#!/bin/sh\nkill -9 $$\n").unwrap();
    std::fs::set_permissions(&killed, std::fs::Permissions::from_mode(0o755)).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["lint", "."])
        .current_dir(&root)
        .env_remove("GITHUB_ACTIONS")
        .env("RASP_SHELLCHECK", &killed)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("shellcheck failed: killed by signal 9"),
        "{stderr}"
    );
    assert_eq!(output.status.code(), Some(0), "{stderr}");
}

#[cfg(unix)]
#[test]
fn missing_go_and_cargo_skip_their_files_with_one_warning_each() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    _ = Command::new("git")
        .args(["init", "-q"])
        .current_dir(&root)
        .status()
        .unwrap();
    std::fs::write(root.join("go.mod"), "module example.com/demo\n\ngo 1.22\n").unwrap();
    std::fs::write(root.join("main.go"), "package main\n\nfunc main() {}\n").unwrap();
    std::fs::write(
        root.join("Cargo.toml"),
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .unwrap();
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("src/lib.rs"), "pub fn demo() {}\n").unwrap();
    let empty = tempfile::tempdir().unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["lint", "."])
        .current_dir(&root)
        .env_remove("GITHUB_ACTIONS")
        .env_remove("RASP_GO")
        .env_remove("RASP_CARGO")
        .env("PATH", empty.path())
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains(
            "warning: Go is not installed, so Go files were only checked for what vet finds without types; install Go or set RASP_GO"
        ),
        "{stderr}"
    );
    assert!(
        stderr.contains(
            "warning: cargo is not installed, so Rust files were not linted; install Rust with rustup or set RASP_CARGO"
        ),
        "{stderr}"
    );
    assert_eq!(stderr.matches("is not installed").count(), 2, "{stderr}");
    assert_eq!(output.status.code(), Some(0), "{stdout}{stderr}");
}

#[test]
fn ruff_s_listing_modes_run_ruff_alone_in_a_mixed_project() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    _ = Command::new("git")
        .args(["init", "-q"])
        .current_dir(&root)
        .status()
        .unwrap();
    std::fs::write(root.join("app.py"), "import os\n").unwrap();
    std::fs::write(root.join("index.js"), "debugger;\n").unwrap();
    for flag in ["--show-files", "--statistics"] {
        let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
            .args(["lint", flag])
            .current_dir(&root)
            .env("NO_COLOR", "1")
            .env_remove("GITHUB_ACTIONS")
            .output()
            .unwrap();
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(!text.contains("no-debugger"), "{flag}: {text}");
        assert!(!text.contains("\"diagnostics\""), "{flag}: {text}");
        assert!(!text.contains("Linted "), "{flag}: {text}");
    }
}
