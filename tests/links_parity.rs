use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

type Key = (String, u64, u64, String);

fn official() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("RASP_PARITY_LYCHEE") {
        return Some(PathBuf::from(path));
    }
    assert!(
        std::env::var_os("CI").is_none(),
        "RASP_PARITY_LYCHEE must point at the official lychee binary in CI"
    );
    None
}

const FILES: &[(&str, &str)] = &[
    (
        "README.md",
        "# Demo\n\n## Getting started\n\nRead the [guide](docs/guide.md) and [setup](docs/guide.md#setup).\nThese are broken: [missing](docs/nope.md), [anchor](#nowhere), [deep](docs/guide.md#install).\nThis works: [start](#getting-started) and [web](https://example.com).\n\n![logo](img/logo.png)\n",
    ),
    (
        "docs/guide.md",
        "# Guide\n\n## Setup\n\nBack to the [readme](../README.md#demo), or [a folder](../src/).\n",
    ),
    (
        "docs/notes with space.md",
        "# Notes\n\nSee [missing page](other%20page.md).\n",
    ),
];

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
    std::fs::create_dir_all(root.join("src")).unwrap();
    (dir, root)
}

fn lychee_findings(lychee: &Path, root: &Path) -> BTreeSet<Key> {
    let output = Command::new(lychee)
        .args([
            "--offline",
            "--include-fragments",
            "--no-progress",
            "--format",
            "json",
        ])
        .args(FILES.iter().map(|(rel, _)| *rel))
        .current_dir(root)
        .output()
        .unwrap();
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let mut keys = BTreeSet::new();
    for (input, entries) in report["error_map"].as_object().unwrap() {
        for entry in entries.as_array().unwrap() {
            let status = entry["status"]["text"].as_str().unwrap();
            let rule = if status.starts_with("File not found") {
                "links/missing-file"
            } else if status.starts_with("Cannot find fragment") {
                "links/missing-fragment"
            } else {
                "links/broken"
            };
            _ = keys.insert((
                input.replace('\\', "/"),
                entry["span"]["line"].as_u64().unwrap(),
                entry["span"]["column"].as_u64().unwrap(),
                rule.to_owned(),
            ));
        }
    }
    keys
}

fn rasp_findings(root: &Path) -> (BTreeSet<Key>, Vec<String>) {
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["lint", "--output-format", "json", "."])
        .current_dir(root)
        .env_remove("RASP_LYCHEE")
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
    let diagnostics = value["diagnostics"].as_array().unwrap();
    let keys = diagnostics
        .iter()
        .filter(|d| d["rule"].as_str().unwrap().starts_with("links/"))
        .map(|d| {
            (
                d["path"].as_str().unwrap().to_owned(),
                d["line"].as_u64().unwrap(),
                d["column"].as_u64().unwrap(),
                d["rule"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    let messages = diagnostics
        .iter()
        .map(|d| d["message"].as_str().unwrap().to_owned())
        .collect();
    (keys, messages)
}

#[test]
fn links_match_lychee() {
    let Some(lychee) = official() else {
        return;
    };
    let (_dir, root) = project();
    let want = lychee_findings(&lychee, &root);
    assert_eq!(want.len(), 5, "{want:?}");
    let (got, messages) = rasp_findings(&root);
    assert_eq!(got, want);
    assert!(
        messages.iter().any(|m| m.ends_with("docs/other page.md")),
        "{messages:?}"
    );
}
