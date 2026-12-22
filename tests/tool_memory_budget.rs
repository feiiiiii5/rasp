#![cfg(unix)]

use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;

fn fake_tidy(dir: &Path, log: &Path, mib: u64) -> PathBuf {
    let path = dir.join("clang-tidy");
    let script = format!(
        "#!/usr/bin/env python3\nimport time\nwith open({log:?}, 'a') as log:\n    log.write(f'start {{time.time()}}\\n')\nheld = b'\\x01' * ({mib} * 1024 * 1024)\ntime.sleep(1.5)\nwith open({log:?}, 'a') as log:\n    log.write(f'end {{time.time()}}\\n')\n",
        log = log.display().to_string(),
    );
    std::fs::write(&path, script).unwrap_or_else(|error| panic!("{error}"));
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
        .unwrap_or_else(|error| panic!("{error}"));
    path
}

fn most_at_once(log: &Path) -> usize {
    let text = std::fs::read_to_string(log).unwrap_or_default();
    let mut events: Vec<(f64, i32)> = text
        .lines()
        .filter_map(|line| {
            let (kind, at) = line.split_once(' ')?;
            Some((at.parse().ok()?, if kind == "start" { 1 } else { -1 }))
        })
        .collect();
    events.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let mut running = 0;
    let mut most = 0;
    for (_, step) in events {
        running += step;
        most = most.max(running);
    }
    usize::try_from(most).unwrap_or_default()
}

fn lint_with(config: &str, mib: u64) -> usize {
    let dir = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let root = dir.path();
    std::fs::create_dir_all(root.join(".git")).unwrap_or_else(|error| panic!("{error}"));
    std::fs::write(root.join("rasp.toml"), config).unwrap_or_else(|error| panic!("{error}"));
    for n in 0..4 {
        std::fs::write(
            root.join(format!("unit{n}.c")),
            "int f(void) { return 0; }\n",
        )
        .unwrap_or_else(|error| panic!("{error}"));
    }
    let tools = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let log = tools.path().join("runs.log");
    let tidy = fake_tidy(tools.path(), &log, mib);
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["lint", "--output-format", "json", "."])
        .current_dir(root)
        .env("RASP_CLANG_TIDY", &tidy)
        .env("RASP_CACHE_DIR", tools.path().join("cache"))
        .env_remove("RASP_NO_CACHE")
        .env_remove("GITHUB_ACTIONS")
        .output()
        .unwrap_or_else(|error| panic!("{error}"));
    let text = std::fs::read_to_string(&log).unwrap_or_default();
    assert_eq!(
        text.lines().filter(|line| line.starts_with("end ")).count(),
        4,
        "{text}{}",
        String::from_utf8_lossy(&output.stderr)
    );
    most_at_once(&log)
}

#[test]
fn hungry_tool_children_wait_for_room_in_the_memory_budget() {
    assert_eq!(lint_with("[limits]\ntotal_memory = 900\n", 300), 1);
}

#[test]
fn small_tool_children_run_side_by_side_within_the_budget() {
    if std::thread::available_parallelism().map_or(1, std::num::NonZero::get) < 2 {
        return;
    }
    assert!(lint_with("[limits]\ntotal_memory = 4096\n", 1) >= 2);
}
