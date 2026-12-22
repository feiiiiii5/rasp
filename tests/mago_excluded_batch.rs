use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

type Key = (String, u64, u64, String);

fn official(env: &str, name: &str) -> Option<PathBuf> {
    if let Some(path) = std::env::var_os(env) {
        return Some(PathBuf::from(path));
    }
    assert!(
        std::env::var_os("CI").is_none(),
        "{env} must point at the official {name} in CI"
    );
    None
}

fn project(files: &[(&str, &str)]) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    _ = Command::new("git")
        .args(["init", "-q"])
        .current_dir(&root)
        .status()
        .unwrap();
    for (rel, text) in files {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    (dir, root)
}

fn rasp(root: &Path, args: &[&str], env: &[(&str, &Path)]) -> std::process::Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_rasp"));
    _ = command
        .args(args)
        .current_dir(root)
        .env_remove("RASP_MAGO")
        .env_remove("GITHUB_ACTIONS");
    for (key, value) in env {
        _ = command.env(key, value);
    }
    command.output().unwrap()
}

fn rasp_findings(root: &Path, env: &[(&str, &Path)]) -> BTreeSet<Key> {
    let output = rasp(root, &["lint", "--output-format", "json", "."], env);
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
fn a_batch_of_files_mago_excludes_does_not_hide_other_findings() {
    let Some(_) = official("RASP_PARITY_MAGO", "mago") else {
        return;
    };
    let source = "<?php\n\n$a = array(1);\necho $a;\n";
    let names: Vec<_> = (0..300).map(|n| format!("generated/f{n:03}.php")).collect();
    let mut files = vec![
        ("mago.toml", "[source]\nexcludes = [\"generated/\"]\n"),
        ("src/a.php", source),
    ];
    files.extend(names.iter().map(|name| (name.as_str(), source)));
    let (_dir, root) = project(&files);
    let output = rasp(&root, &["lint", "."], &[]);
    let text = String::from_utf8_lossy(&output.stderr);
    assert!(!text.contains("could not run"), "{text}");
    let found: BTreeSet<_> = rasp_findings(&root, &[])
        .into_iter()
        .map(|(path, ..)| path)
        .collect();
    assert_eq!(found, ["src/a.php".to_owned()].into());
}
