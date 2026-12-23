use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{Duration, Instant};

fn project(config: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let root = dir.path();
    std::fs::create_dir_all(root.join(".git")).unwrap_or_else(|error| panic!("{error}"));
    for (rel, text) in [
        ("rasp.toml", config),
        ("deploy.sh", "if [ -n \"$1\" ]; then\necho   \"hi\"\nfi\n"),
    ] {
        std::fs::write(root.join(rel), text).unwrap_or_else(|error| panic!("{error}"));
    }
    dir
}

#[cfg(unix)]
fn fake(dir: &Path, name: &str, body: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt as _;
    let path = dir.join(name);
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap_or_else(|error| panic!("{error}"));
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
        .unwrap_or_else(|error| panic!("{error}"));
    path
}

#[cfg(windows)]
fn fake(dir: &Path, name: &str, body: &str) -> PathBuf {
    let path = dir.join(format!("{name}.cmd"));
    std::fs::write(&path, format!("@echo off\r\n{body}\r\n"))
        .unwrap_or_else(|error| panic!("{error}"));
    path
}

fn rasp(root: &Path, shfmt: &Path) -> Command {
    rasp_with(root, "RASP_SHFMT", shfmt)
}

fn rasp_with(root: &Path, tool_env: &str, tool: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_rasp"));
    _ = command
        .args(["fmt", "--check", "."])
        .current_dir(root)
        .env("NO_COLOR", "1")
        .env("RASP_NO_CACHE", "1")
        .env(tool_env, tool)
        .env_remove("GITHUB_ACTIONS");
    command
}

fn slow_body() -> &'static str {
    if cfg!(windows) {
        "ping -n 31 127.0.0.1 >nul"
    } else {
        "sleep 30"
    }
}

fn text(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

#[test]
fn a_formatter_past_the_time_limit_is_skipped_and_the_run_finishes() {
    let dir = project("[limits]\ntimeout = 1\n");
    let tools = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let slow = fake(tools.path(), "slow", slow_body());
    let started = Instant::now();
    let output = rasp(dir.path(), &slow)
        .output()
        .unwrap_or_else(|error| panic!("{error}"));
    let text = text(&output);
    assert!(started.elapsed() < Duration::from_secs(20), "{text}");
    assert!(
        text.contains("skipped: deploy.sh (slow timed out after 1s)"),
        "{text}"
    );
    assert_eq!(output.status.code(), Some(0), "{text}");
}

#[test]
fn a_batched_java_format_past_the_time_limit_skips_its_files() {
    let dir = project("[limits]\ntimeout = 1\n");
    for name in ["A", "B", "C"] {
        std::fs::write(
            dir.path().join(format!("{name}.java")),
            format!("class {name} {{ }}\n"),
        )
        .unwrap_or_else(|error| panic!("{error}"));
    }
    std::fs::remove_file(dir.path().join("deploy.sh")).unwrap_or_else(|error| panic!("{error}"));
    let tools = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let slow = fake(tools.path(), "slowjava", slow_body());
    let started = Instant::now();
    let output = rasp_with(dir.path(), "RASP_GOOGLE_JAVA_FORMAT", &slow)
        .output()
        .unwrap_or_else(|error| panic!("{error}"));
    let text = text(&output);
    assert!(started.elapsed() < Duration::from_secs(20), "{text}");
    for name in ["A", "B", "C"] {
        assert!(
            text.contains(&format!(
                "skipped: {name}.java (slowjava timed out after 1s)"
            )),
            "{text}"
        );
    }
    assert_eq!(output.status.code(), Some(0), "{text}");
}

#[cfg(unix)]
#[test]
fn a_formatter_past_the_memory_limit_is_skipped() {
    if Command::new("python3").arg("--version").output().is_err() {
        return;
    }
    let dir = project("[limits]\nmemory = 100\n");
    let tools = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let hungry = fake(
        tools.path(),
        "hungry",
        "exec python3 -c 'import time; data = b\"x\" * (600 * 1024 * 1024); time.sleep(30)'",
    );
    let started = Instant::now();
    let output = rasp(dir.path(), &hungry)
        .output()
        .unwrap_or_else(|error| panic!("{error}"));
    let text = text(&output);
    assert!(started.elapsed() < Duration::from_secs(20), "{text}");
    assert!(
        text.contains("skipped: deploy.sh (hungry used more than 100 MiB of memory)"),
        "{text}"
    );
    assert_eq!(output.status.code(), Some(0), "{text}");
}

#[cfg(unix)]
#[test]
fn a_terminated_rasp_takes_its_formatter_and_its_children_down() {
    use std::os::unix::process::ExitStatusExt as _;
    use std::process::Stdio;

    use nix::sys::signal::{Signal, kill, killpg};
    use nix::unistd::Pid;

    let dir = project("");
    let tools = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let marker = tools.path().join("group");
    let slow = fake(
        tools.path(),
        "slow",
        &format!("echo $$ > '{}'\nsleep 60\necho done", marker.display()),
    );
    let mut child = rasp(dir.path(), &slow)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap_or_else(|error| panic!("{error}"));
    let started = Instant::now();
    let group = loop {
        if let Some(group) = std::fs::read_to_string(&marker)
            .ok()
            .and_then(|text| text.trim().parse::<i32>().ok())
        {
            break group;
        }
        assert!(
            started.elapsed() < Duration::from_secs(30),
            "the fake formatter never started"
        );
        std::thread::sleep(Duration::from_millis(50));
    };
    let rasp_pid =
        Pid::from_raw(i32::try_from(child.id()).unwrap_or_else(|error| panic!("{error}")));
    kill(rasp_pid, Signal::SIGTERM).unwrap_or_else(|error| panic!("{error}"));
    let status = child.wait().unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(status.signal(), Some(Signal::SIGTERM as i32), "{status:?}");
    let ended = Instant::now();
    while killpg(Pid::from_raw(group), None).is_ok() {
        assert!(
            ended.elapsed() < Duration::from_secs(5),
            "the formatter's process group outlived rasp"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[cfg(windows)]
#[test]
fn a_killed_rasp_takes_its_formatter_down() {
    use std::process::Stdio;

    let dir = project("");
    let tools = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let began = tools.path().join("began");
    let ended = tools.path().join("ended");
    let slow = fake(
        tools.path(),
        "slow",
        &format!(
            "echo began> \"{}\"\r\nping -n 5 127.0.0.1 >nul\r\necho ended> \"{}\"",
            began.display(),
            ended.display()
        ),
    );
    let mut child = rasp(dir.path(), &slow)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap_or_else(|error| panic!("{error}"));
    let started = Instant::now();
    while !began.exists() {
        assert!(
            started.elapsed() < Duration::from_secs(30),
            "the fake formatter never started"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    child.kill().unwrap_or_else(|error| panic!("{error}"));
    drop(child.wait());
    std::thread::sleep(Duration::from_secs(8));
    assert!(!ended.exists(), "the formatter outlived rasp");
}
