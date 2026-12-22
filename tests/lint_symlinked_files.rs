#![cfg(unix)]

use std::process::Command;

#[test]
fn a_finding_in_a_symlinked_file_names_the_link() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("package")).unwrap();
    std::fs::write(dir.path().join("package/real.py"), "import os\n").unwrap();
    std::os::unix::fs::symlink("package/real.py", dir.path().join("link.py")).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["lint", "--output-format", "json"])
        .current_dir(dir.path())
        .env("RASP_NO_CACHE", "1")
        .output()
        .unwrap();
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let paths: Vec<&str> = report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|found| found["path"].as_str().unwrap())
        .collect();
    assert_eq!(paths, ["link.py", "package/real.py"]);
}
