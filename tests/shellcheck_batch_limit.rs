#![cfg(unix)]

use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

const SMALL: &str = r#"{"comments":[{"file":"small.sh","line":2,"endLine":2,"column":6,"endColumn":8,"level":"info","code":2086,"message":"Double quote to prevent globbing and word splitting.","fix":null}]}"#;

fn fake_shellcheck(dir: &Path, log: &Path) -> PathBuf {
    let path = dir.join("shellcheck");
    let script = format!(
        "#!/bin/sh\necho \"$*\" >> '{}'\ncase \"$*\" in *big.sh*) sleep 30 ;; esac\ncase \"$*\" in *small.sh*) echo '{SMALL}' ;; *) echo '{{\"comments\":[]}}' ;; esac\nexit 1\n",
        log.display()
    );
    std::fs::write(&path, script).unwrap_or_else(|error| panic!("{error}"));
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
        .unwrap_or_else(|error| panic!("{error}"));
    path
}

fn lint(root: &Path, shellcheck: &Path, cache: &Path) -> serde_json::Value {
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["lint", "--output-format", "json", "."])
        .current_dir(root)
        .env("RASP_SHELLCHECK", shellcheck)
        .env("RASP_CACHE_DIR", cache)
        .env_remove("RASP_NO_CACHE")
        .env_remove("GITHUB_ACTIONS")
        .output()
        .unwrap_or_else(|error| panic!("{error}"));
    serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
        panic!(
            "rasp lint printed invalid JSON ({error}): {}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    })
}

#[test]
fn a_stopped_batch_keeps_its_other_files_and_names_the_one_at_fault() {
    let dir = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let root = dir.path();
    std::fs::create_dir_all(root.join(".git")).unwrap_or_else(|error| panic!("{error}"));
    for (rel, text) in [
        ("rasp.toml", "[limits]\ntimeout = 1\n"),
        ("big.sh", "#!/bin/sh\necho big\n"),
        ("small.sh", "#!/bin/sh\necho $1\n"),
    ] {
        std::fs::write(root.join(rel), text).unwrap_or_else(|error| panic!("{error}"));
    }
    let tools = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let log = tools.path().join("runs.log");
    let shellcheck = fake_shellcheck(tools.path(), &log);
    let cache = tools.path().join("cache");
    for run in 1..=2 {
        let started = Instant::now();
        let value = lint(root, &shellcheck, &cache);
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "run {run}: {value}"
        );
        let found: Vec<(&str, &str)> =
            value["diagnostics"]
                .as_array()
                .map_or_default(|diagnostics| {
                    diagnostics
                        .iter()
                        .map(|d| {
                            (
                                d["path"].as_str().unwrap_or_default(),
                                d["rule"].as_str().unwrap_or_default(),
                            )
                        })
                        .collect()
                });
        assert_eq!(
            found,
            [("small.sh", "shellcheck/SC2086")],
            "run {run}: {value}"
        );
        assert_eq!(value["summary"]["complete"], false, "run {run}: {value}");
        let failed: Vec<&str> = value["failed"].as_array().map_or_default(|failed| {
            failed
                .iter()
                .map(|f| f["message"].as_str().unwrap_or_default())
                .collect()
        });
        assert_eq!(
            failed,
            ["shellcheck could not lint big.sh: shellcheck timed out after 1s"],
            "run {run}: {value}"
        );
        let alone = std::fs::read_to_string(&log)
            .unwrap_or_default()
            .lines()
            .filter(|line| *line == "--format=json1 -- big.sh")
            .count();
        assert_eq!(alone, run, "big.sh was not rerun alone on run {run}");
    }
}
