#![cfg(target_os = "linux")]

use std::io::{BufRead as _, BufReader};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn alive(pid: &str) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| {
        stat.rsplit_once(") ")
            .is_some_and(|(_, rest)| !rest.starts_with('Z'))
    })
}

fn still_alive_after_parent_is_killed(spawned_by_rasp: bool) -> bool {
    let dir = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let mut parent = Command::new("sh");
    _ = parent
        .args(["-c", "exec 3<&0; \"$0\" grep needle <&3 & echo $!; wait"])
        .arg(env!("CARGO_BIN_EXE_rasp"))
        .current_dir(dir.path())
        .env_remove("RASP_SPAWNED_BY_RASP")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    if spawned_by_rasp {
        _ = parent.env("RASP_SPAWNED_BY_RASP", "1");
    }
    let mut parent = parent.spawn().unwrap_or_else(|error| panic!("{error}"));
    let stdin = parent.stdin.take();
    let stdout = parent.stdout.take().unwrap_or_else(|| panic!("no stdout"));
    let mut pid = String::new();
    _ = BufReader::new(stdout)
        .read_line(&mut pid)
        .unwrap_or_else(|error| panic!("{error}"));
    let pid = pid.trim().to_owned();
    assert!(
        Path::new(&format!("/proc/{pid}")).exists(),
        "rasp {pid} did not start"
    );
    std::thread::sleep(Duration::from_millis(500));
    assert!(
        alive(&pid),
        "rasp {pid} exited before its parent was killed"
    );
    parent.kill().unwrap_or_else(|error| panic!("{error}"));
    drop(parent.wait());
    let deadline = Instant::now() + Duration::from_secs(10);
    while alive(&pid) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    let survived = alive(&pid);
    if survived {
        drop(Command::new("kill").args(["-TERM", &pid]).status());
    }
    drop(stdin);
    survived
}

#[test]
fn a_rasp_started_by_rasp_ends_when_its_parent_is_killed() {
    assert!(!still_alive_after_parent_is_killed(true));
}

#[test]
fn a_rasp_started_by_anything_else_outlives_its_parent() {
    assert!(still_alive_after_parent_is_killed(false));
}
