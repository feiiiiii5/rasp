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
fn every_name_rubocop_reads_is_formatted_and_linted() {
    let Some(rubocop) = official("RASP_PARITY_RUBOCOP", "rubocop") else {
        return;
    };
    let env: &[(&str, &Path)] = &[("RASP_RUBOCOP", &rubocop)];
    let names = [
        "Dangerfile",
        "Guardfile",
        "Podfile",
        "Vagrantfile",
        "app/views/show.json.jbuilder",
        "demo.podspec",
        "fastlane/Fastfile",
        "lib/tasks/a.thor",
    ];
    let others = ["demo.spec", "db.schema", "lib/l10n/app_en.arb"];
    let source = "x  =  1\nputs x\n";
    let files: Vec<_> = names
        .iter()
        .chain(&others)
        .map(|name| (*name, source))
        .collect();
    let (_dir, root) = project(&files);
    let found: BTreeSet<_> = rasp_findings(&root, env)
        .into_iter()
        .map(|(path, ..)| path)
        .collect();
    assert_eq!(found, names.map(str::to_owned).into());
    drop(rasp(&root, &["fmt", "."], env));
    let read = |rel: &str| std::fs::read_to_string(root.join(rel)).unwrap();
    for name in names {
        assert_eq!(read(name), "x = 1\nputs x\n", "{name}");
    }
    for name in others {
        assert_eq!(read(name), source, "{name}");
    }
}
