use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

fn official() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("RASP_PARITY_HADOLINT") {
        return Some(PathBuf::from(path));
    }
    assert!(
        std::env::var_os("CI").is_none(),
        "RASP_PARITY_HADOLINT must point at the official hadolint binary in CI"
    );
    None
}

const FILES: &[(&str, &str)] = &[
    (
        "Dockerfile",
        "FROM ubuntu\nRUN apt-get update && apt-get install -y curl\nRUN cd /tmp\nADD a.txt /a\nMAINTAINER someone\n",
    ),
    (
        "services/api/Dockerfile.prod",
        "FROM node:latest AS build\nWORKDIR app\nRUN npm install\nCOPY . .\nRUN sudo chmod 777 /app\nEXPOSE 99999\nCMD npm start\n",
    ),
    (
        "docker/worker.dockerfile",
        "FROM python:3.13-slim\n# hadolint ignore=DL3013\nRUN pip install requests\nRUN echo $HOME && cd / && ls\nUSER root\n",
    ),
];

type Key = (String, u64, u64, String);

fn project() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    _ = Command::new("git")
        .args(["init", "-q"])
        .current_dir(&root)
        .status()
        .unwrap();
    for (rel, text) in FILES {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    (dir, root)
}

fn hadolint_findings(hadolint: &Path, root: &Path) -> BTreeSet<Key> {
    let output = Command::new(hadolint)
        .args(["--format=json", "--no-color"])
        .args(FILES.iter().map(|(rel, _)| *rel))
        .current_dir(root)
        .output()
        .unwrap();
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    value
        .as_array()
        .unwrap()
        .iter()
        .map(|f| {
            (
                f["file"].as_str().unwrap().to_owned(),
                f["line"].as_u64().unwrap(),
                f["column"].as_u64().unwrap(),
                format!("hadolint/{}", f["code"].as_str().unwrap()),
            )
        })
        .collect()
}

fn rasp_findings(root: &Path) -> BTreeSet<Key> {
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["lint", "--output-format", "json", "."])
        .current_dir(root)
        .env_remove("RASP_HADOLINT")
        .env_remove("GITHUB_ACTIONS")
        .output()
        .unwrap();
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap_or_else(|e| {
        panic!(
            "rasp lint printed invalid JSON ({e}): {}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    });
    value["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| {
            (
                d["path"].as_str().unwrap().to_owned(),
                d["line"].as_u64().unwrap(),
                d["column"].as_u64().unwrap(),
                d["rule"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

#[test]
fn lint_matches_hadolint() {
    let Some(hadolint) = official() else {
        return;
    };
    let (_dir, root) = project();
    let want = hadolint_findings(&hadolint, &root);
    assert!(want.len() > 5, "the corpus triggers hadolint");
    assert_eq!(rasp_findings(&root), want);
}

#[test]
fn lint_respects_hadolint_config_and_rasp_rules() {
    let Some(hadolint) = official() else {
        return;
    };
    let (_dir, root) = project();
    std::fs::write(
        root.join(".hadolint.yaml"),
        "ignored:\n  - DL3006\noverride:\n  error:\n    - DL3003\n",
    )
    .unwrap();
    let want = hadolint_findings(&hadolint, &root);
    assert!(
        want.iter().all(|k| k.3 != "hadolint/DL3006"),
        "config applies"
    );
    assert_eq!(rasp_findings(&root), want);
    std::fs::write(
        root.join("rasp.toml"),
        "[rules]\n\"hadolint/DL3020\" = \"off\"\n",
    )
    .unwrap();
    let filtered: BTreeSet<Key> = want
        .into_iter()
        .filter(|k| k.3 != "hadolint/DL3020")
        .collect();
    assert_eq!(rasp_findings(&root), filtered);
}
