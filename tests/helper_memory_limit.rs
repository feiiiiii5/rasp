#![cfg(unix)]

use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

const FAKE_ACTIONLINT: &str = r#"#!/bin/sh
for file; do :; done
case "$file" in
*big.yml)
  python3 -c 'import time; held = b"x" * (600 * 1024 * 1024); time.sleep(30)' &
  echo $! > "$HELPER_PID"
  wait
  ;;
esac
printf '[{"message":"m","filepath":"%s","line":1,"column":1,"kind":"events","snippet":"","end_column":2}]' "$file"
exit 1
"#;

fn script(path: PathBuf, text: &str) -> PathBuf {
    std::fs::write(&path, text).unwrap_or_else(|error| panic!("{error}"));
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
        .unwrap_or_else(|error| panic!("{error}"));
    path
}

fn is_running(pid: &Path) -> bool {
    let pid = std::fs::read_to_string(pid).unwrap_or_else(|error| panic!("{error}"));
    let pid = pid.trim().parse().unwrap_or_else(|error| panic!("{error}"));
    nix::sys::signal::kill(nix::unistd::Pid::from_raw(pid), None).is_ok()
}

#[test]
fn a_helper_past_the_memory_limit_stops_its_tool_and_keeps_the_other_files_findings() {
    let dir = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let root = dir.path();
    let workflows = root.join(".github/workflows");
    std::fs::create_dir_all(&workflows).unwrap_or_else(|error| panic!("{error}"));
    std::fs::create_dir_all(root.join(".git")).unwrap_or_else(|error| panic!("{error}"));
    std::fs::write(root.join("rasp.toml"), "[limits]\nmemory = 200\n")
        .unwrap_or_else(|error| panic!("{error}"));
    for name in ["big.yml", "small.yml"] {
        std::fs::write(workflows.join(name), "on: push\njobs: {}\n")
            .unwrap_or_else(|error| panic!("{error}"));
    }
    let tools = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let actionlint = script(tools.path().join("actionlint"), FAKE_ACTIONLINT);
    let shellcheck = script(tools.path().join("shellcheck"), "#!/bin/sh\nexit 0\n");
    let helper = tools.path().join("helper.pid");
    let started = Instant::now();
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["lint", "--output-format", "json", "."])
        .current_dir(root)
        .env("RASP_ACTIONLINT", &actionlint)
        .env("RASP_SHELLCHECK", &shellcheck)
        .env("RASP_NO_CACHE", "1")
        .env("HELPER_PID", &helper)
        .env_remove("GITHUB_ACTIONS")
        .output()
        .unwrap_or_else(|error| panic!("{error}"));
    assert!(started.elapsed() < Duration::from_secs(20));
    let report: serde_json::Value =
        serde_json::from_slice(&output.stdout).unwrap_or_else(|error| panic!("{error}"));
    let files: Vec<&str> = report["diagnostics"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|found| found["rule"] == "actionlint/events")
        .filter_map(|found| found["path"].as_str())
        .collect();
    assert_eq!(files, [".github/workflows/small.yml"], "{report}");
    let failed: Vec<&str> = report["failed"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|failure| failure["message"].as_str())
        .collect();
    assert_eq!(
        failed,
        [
            "actionlint could not lint .github/workflows/big.yml: actionlint used more than 200 MiB of memory"
        ],
        "{report}"
    );
    assert!(!is_running(&helper));
}
