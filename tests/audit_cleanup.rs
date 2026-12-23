use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use sysinfo::{ProcessRefreshKind, ProcessStatus, ProcessesToUpdate, System, UpdateKind};

const QUIET: &str = "<!doctype html>\n<html lang=\"en\"><head><meta name=\"viewport\" content=\"width=device-width\"><title>x</title></head><body><main><h1>x</h1></main></body></html>\n";
const GONE_WITHIN: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Process {
    pid: u32,
    parent: u32,
    started: u64,
    line: String,
}

fn processes() -> Vec<Process> {
    let mut system = System::new();
    _ = system.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing()
            .without_tasks()
            .with_cmd(UpdateKind::Always),
    );
    system
        .processes()
        .iter()
        .filter(|(_, process)| process.status() != ProcessStatus::Zombie)
        .map(|(pid, process)| Process {
            pid: pid.as_u32(),
            parent: process.parent().map_or(0, sysinfo::Pid::as_u32),
            started: process.start_time(),
            line: std::iter::once(process.name())
                .chain(process.cmd().iter().map(std::ffi::OsString::as_os_str))
                .map(|part| part.to_string_lossy().chars().take(300).collect::<String>())
                .collect::<Vec<_>>()
                .join(" "),
        })
        .collect()
}

struct Project {
    dir: tempfile::TempDir,
    scratch: tempfile::TempDir,
}

impl Project {
    fn new(page: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(".git")).unwrap();
        std::fs::create_dir_all(dir.path().join("dist")).unwrap();
        std::fs::write(dir.path().join("dist/index.html"), page).unwrap();
        Self {
            dir,
            scratch: tempfile::Builder::new()
                .prefix("ra")
                .tempdir_in(if cfg!(unix) {
                    PathBuf::from("/tmp")
                } else {
                    std::env::temp_dir()
                })
                .unwrap(),
        }
    }

    fn marker(&self) -> String {
        self.scratch
            .path()
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned()
    }

    fn start(&self) -> Child {
        let mut command = Command::new(env!("CARGO_BIN_EXE_rasp"));
        _ = command
            .args(["audit", "web", "dist", "--no-static", "--no-cache"])
            .args(["--runs", "1", "--form-factor", "desktop"])
            .current_dir(self.dir.path())
            .env_remove("GITHUB_ACTIONS")
            .env_remove("GITHUB_STEP_SUMMARY")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        for name in ["TMPDIR", "TEMP", "TMP"] {
            _ = command.env(name, self.scratch.path());
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt as _;
            _ = command.creation_flags(0x200);
        }
        command.spawn().unwrap()
    }

    fn folders(&self) -> Vec<PathBuf> {
        std::fs::read_dir(self.scratch.path())
            .unwrap()
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| {
                path.file_name()
                    .is_some_and(|name| name.to_string_lossy().starts_with("rasp-"))
            })
            .collect()
    }

    fn started_by(&self, rasp: u32) -> BTreeSet<Process> {
        let all = processes();
        let born = all
            .iter()
            .find(|process| process.pid == rasp)
            .map_or(0, |process| process.started);
        let mut family = BTreeSet::from([rasp]);
        loop {
            let known = family.len();
            let children: BTreeSet<u32> = all
                .iter()
                .filter(|process| family.contains(&process.parent) && process.started >= born)
                .map(|process| process.pid)
                .collect();
            family.extend(children);
            if family.len() == known {
                break;
            }
        }
        let marker = self.marker();
        all.into_iter()
            .filter(|process| process.pid != rasp)
            .filter(|process| family.contains(&process.pid) || process.line.contains(&marker))
            .collect()
    }

    fn assert_nothing_is_left(&self, seen: &BTreeSet<Process>, when: &str) {
        let marker = self.marker();
        let started = Instant::now();
        loop {
            let left: Vec<Process> = processes()
                .into_iter()
                .filter(|process| {
                    process.line.contains(&marker)
                        || seen
                            .iter()
                            .any(|old| (old.pid, old.started) == (process.pid, process.started))
                })
                .collect();
            let folders = self.folders();
            if left.is_empty() && folders.is_empty() {
                break;
            }
            assert!(
                started.elapsed() < GONE_WITHIN,
                "{when}: {folders:?} {left:#?}"
            );
            std::thread::sleep(Duration::from_millis(100));
        }
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(
            self.folders(),
            Vec::<PathBuf>::new(),
            "{when}: it came back"
        );
    }
}

#[cfg(unix)]
fn send(signal: &str, rasp: u32) {
    let sent = Command::new("kill")
        .args([format!("-{signal}"), rasp.to_string()])
        .status()
        .unwrap();
    assert!(sent.success());
}

#[cfg(windows)]
fn send(signal: &str, rasp: u32) {
    assert_eq!(signal, "BREAK");
    let script = format!(
        "$k = Add-Type -PassThru -Name K -Namespace W -MemberDefinition '[DllImport(\"kernel32.dll\", SetLastError=true)] public static extern bool GenerateConsoleCtrlEvent(uint e, uint g);'; if (-not $k::GenerateConsoleCtrlEvent(1, {rasp})) {{ exit 1 }}"
    );
    let sent = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .status()
        .unwrap();
    assert!(sent.success(), "the console event was not sent");
}

const SIGNALS: &[&str] = if cfg!(windows) {
    &["KILL", "BREAK"]
} else {
    &["KILL", "TERM", "INT"]
};

fn prepared(root: &Path) {
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["audit", "web", "dist", "--no-static", "--runs", "1"])
        .args(["--form-factor", "desktop"])
        .current_dir(root)
        .env_remove("GITHUB_ACTIONS")
        .env_remove("GITHUB_STEP_SUMMARY")
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
#[ignore = "needs Node.js and Chrome, and downloads Lighthouse; run with --ignored"]
fn a_killed_audit_leaves_no_process_and_no_folder() {
    prepared(Project::new(QUIET).dir.path());
    let busy = QUIET.replace(
        "</main>",
        "</main><script>setTimeout(() => { for (;;) {} }, 300)</script>",
    );
    for signal in SIGNALS.iter().copied() {
        for delay in [0, 2000] {
            let project = Project::new(&busy);
            let mut child = project.start();
            let started = Instant::now();
            let mut seen = BTreeSet::new();
            while !seen
                .iter()
                .any(|process: &Process| process.line.contains("--type=renderer"))
            {
                assert!(
                    started.elapsed() < Duration::from_mins(1),
                    "Chrome did not start: {seen:#?}"
                );
                std::thread::sleep(Duration::from_millis(50));
                seen = project.started_by(child.id());
            }
            std::thread::sleep(Duration::from_millis(delay));
            seen.append(&mut project.started_by(child.id()));
            let names: BTreeSet<&str> = seen
                .iter()
                .filter_map(|process| process.line.split(' ').next())
                .collect();
            println!("{signal} after {delay} ms ends {names:?}");
            for process in &seen {
                if let Some((_, database)) = process.line.split_once("--database=") {
                    assert!(
                        database.contains(&project.marker()),
                        "a crash dump holds the memory of the page: {database}"
                    );
                }
            }
            assert!(!project.folders().is_empty(), "the scratch folder exists");
            if signal == "KILL" {
                child.kill().unwrap();
            } else {
                send(signal, child.id());
            }
            assert!(!child.wait().unwrap().success());
            project.assert_nothing_is_left(&seen, &format!("{signal} after {delay} ms"));
        }
    }
}

#[test]
#[ignore = "needs Node.js and Chrome, and downloads Lighthouse; run with --ignored"]
fn an_audit_that_is_killed_while_it_starts_leaves_nothing() {
    prepared(Project::new(QUIET).dir.path());
    for delay in [0, 20, 50, 80, 120, 200, 350, 600, 1000] {
        let project = Project::new(QUIET);
        let mut child = project.start();
        std::thread::sleep(Duration::from_millis(delay));
        let seen = project.started_by(child.id());
        child.kill().unwrap();
        drop(child.wait());
        project.assert_nothing_is_left(&seen, &format!("after {delay} ms"));
    }
}

#[test]
#[ignore = "needs Node.js and Chrome, and downloads Lighthouse; run with --ignored"]
fn a_finished_audit_leaves_nothing() {
    let project = Project::new(QUIET);
    let mut child = project.start();
    let mut seen = BTreeSet::new();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        seen.append(&mut project.started_by(child.id()));
        std::thread::sleep(Duration::from_millis(200));
    };
    assert!(status.success());
    assert!(!seen.is_empty(), "the audit started something");
    assert_eq!(project.folders(), Vec::<PathBuf>::new());
    project.assert_nothing_is_left(&seen, "after a finished audit");
}

#[test]
#[ignore = "needs Node.js and Chrome, and downloads Lighthouse; run with --ignored"]
fn an_audit_that_is_killed_while_it_ends_leaves_nothing() {
    prepared(Project::new(QUIET).dir.path());
    for delay in [0, 10, 30, 60, 100, 150] {
        let project = Project::new(QUIET);
        let mut child = project.start();
        let mut seen = BTreeSet::new();
        let chrome = |process: &Process| process.line.contains("--type=renderer");
        while !seen.iter().any(chrome) {
            seen = project.started_by(child.id());
        }
        while project.started_by(child.id()).iter().any(chrome) {
            std::thread::sleep(Duration::from_millis(5));
        }
        std::thread::sleep(Duration::from_millis(delay));
        child.kill().unwrap();
        println!("{delay} ms after Chrome: {}", child.wait().unwrap());
        project.assert_nothing_is_left(&seen, &format!("{delay} ms after Chrome"));
    }
}

#[cfg(unix)]
#[test]
#[ignore = "needs Node.js and Chrome, and downloads Lighthouse; run with --ignored"]
fn a_long_temporary_folder_does_not_keep_chrome_from_starting() {
    let project = Project::new(QUIET);
    let long = project.scratch.path().join("a".repeat(100));
    std::fs::create_dir_all(&long).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["audit", "web", "dist", "--no-static", "--no-cache"])
        .args(["--runs", "1", "--form-factor", "desktop"])
        .current_dir(project.dir.path())
        .env("TMPDIR", &long)
        .env_remove("GITHUB_ACTIONS")
        .env_remove("GITHUB_STEP_SUMMARY")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "{said}");
}
