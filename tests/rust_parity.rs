use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

const FILES: &[(&str, &str)] = &[
    (
        "Cargo.toml",
        "[workspace]\nmembers = [\"app\"]\nresolver = \"3\"\n\n[workspace.package]\nedition = \"2024\"\n",
    ),
    (
        "app/Cargo.toml",
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition.workspace = true\n",
    ),
    ("rustfmt.toml", "max_width = 70\n"),
    (
        "app/src/main.rs",
        "mod util;\nfn main(){\n    let v:Vec<i32>=vec![1,2,3];\n    if v.len() == 0 { println!(\"empty\"); }\n    let unused = 5;\n    println!(\"{}\", util::double(v.iter().map(|x| x.clone()).sum()));\n}\n",
    ),
    (
        "app/src/util.rs",
        "pub fn double(x:i32)->i32{ return x*2 }\npub fn label(name: &String) -> String { format!(\"{}\", name) }\n",
    ),
];

const SPLIT_FILES: &[(&str, &str)] = &[
    (
        "Cargo.toml",
        "[workspace]\nmembers = [\"alpha\", \"beta\"]\nresolver = \"3\"\n\n[workspace.package]\nedition = \"2024\"\n",
    ),
    (
        "alpha/Cargo.toml",
        "[package]\nname = \"alpha\"\nversion = \"0.1.0\"\nedition.workspace = true\n",
    ),
    (
        "alpha/src/lib.rs",
        "#![deny(clippy::needless_return)]\npub fn one() -> i32 {\n    return 1;\n}\n",
    ),
    (
        "beta/Cargo.toml",
        "[package]\nname = \"beta\"\nversion = \"0.1.0\"\nedition.workspace = true\n",
    ),
    (
        "beta/src/lib.rs",
        "pub fn two(name: &String) -> usize {\n    name.len()\n}\n",
    ),
];

type Key = (String, u64, u64, String);

fn cargo() -> Option<PathBuf> {
    let found = Command::new("cargo")
        .args(["clippy", "--version"])
        .output()
        .is_ok_and(|o| o.status.success());
    if found {
        return Some(PathBuf::from("cargo"));
    }
    assert!(
        std::env::var_os("CI").is_none(),
        "cargo clippy must be installed in CI"
    );
    None
}

fn project(name: &str) -> (tempfile::TempDir, PathBuf) {
    project_with(name, FILES)
}

fn project_with(name: &str, files: &[(&str, &str)]) -> (tempfile::TempDir, PathBuf) {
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
    std::fs::write(root.join(".gitignore"), format!("/target\n# {name}\n")).unwrap();
    (dir, root)
}

fn rasp(root: &Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(args)
        .current_dir(root)
        .env("CARGO_BUILD_JOBS", "1")
        .env_remove("CARGO_TARGET_DIR")
        .env_remove("GITHUB_ACTIONS")
        .output()
        .unwrap()
}

fn official(cargo: &Path, root: &Path, args: &[&str]) -> std::process::Output {
    Command::new(cargo)
        .args(args)
        .current_dir(root)
        .env("CARGO_BUILD_JOBS", "1")
        .env_remove("CARGO_TARGET_DIR")
        .output()
        .unwrap()
}

#[test]
fn fmt_matches_cargo_fmt() {
    let Some(cargo) = cargo() else {
        return;
    };
    let (_expected_dir, expected) = project("fmt-expected");
    assert!(
        official(&cargo, &expected, &["fmt", "--all"])
            .status
            .success()
    );
    let (_dir, root) = project("fmt");
    let output = rasp(&root, &["fmt", "."]);
    assert!(
        output.status.success(),
        "rasp fmt failed: {}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    for (rel, original) in FILES.iter().filter(|(rel, _)| rel.ends_with("rs")) {
        let got = std::fs::read_to_string(root.join(rel)).unwrap();
        assert_ne!(got, *original, "{rel} was reformatted");
        assert_eq!(
            got,
            std::fs::read_to_string(expected.join(rel)).unwrap(),
            "{rel} differs from cargo fmt"
        );
    }
}

fn clippy_findings(cargo: &Path, root: &Path) -> BTreeSet<Key> {
    let output = official(
        cargo,
        root,
        &[
            "clippy",
            "--workspace",
            "--all-targets",
            "--keep-going",
            "--message-format=json",
        ],
    );
    let mut keys = BTreeSet::new();
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        let value: serde_json::Value = serde_json::from_str(line).unwrap();
        if value["reason"] != "compiler-message" {
            continue;
        }
        let message = &value["message"];
        if !matches!(message["level"].as_str(), Some("error" | "warning")) {
            continue;
        }
        let Some(span) = message["spans"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["is_primary"] == true)
        else {
            continue;
        };
        let code = message["code"]["code"].as_str().unwrap_or("rustc");
        let rule = code
            .strip_prefix("clippy::")
            .map_or_else(|| format!("rustc/{code}"), |lint| format!("clippy/{lint}"));
        _ = keys.insert((
            span["file_name"].as_str().unwrap().replace('\\', "/"),
            span["line_start"].as_u64().unwrap(),
            span["column_start"].as_u64().unwrap(),
            rule,
        ));
    }
    keys
}

fn rasp_findings(root: &Path) -> BTreeSet<Key> {
    let output = rasp(root, &["lint", "--output-format", "json", "."]);
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap_or_else(|e| {
        panic!(
            "rasp lint printed invalid JSON ({e}): {}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    });
    let found: Vec<Key> = value["diagnostics"]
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
        .collect();
    let unique: BTreeSet<Key> = found.iter().cloned().collect();
    assert_eq!(
        found.len(),
        unique.len(),
        "each finding is reported once, like cargo's own output: {found:?}"
    );
    unique
}

#[test]
fn lint_matches_cargo_clippy() {
    let Some(cargo) = cargo() else {
        return;
    };
    let (_dir, root) = project("lint");
    let want = clippy_findings(&cargo, &root);
    assert!(
        want.iter().any(|k| k.3.starts_with("clippy/")),
        "clippy lints fire: {want:?}"
    );
    assert!(
        want.iter().any(|k| k.3 == "rustc/unused_variables"),
        "rustc lints fire: {want:?}"
    );
    assert_eq!(rasp_findings(&root), want);
}

#[test]
fn lint_reports_crates_checked_after_a_failing_one() {
    let Some(cargo) = cargo() else {
        return;
    };
    let (_dir, root) = project_with("split", SPLIT_FILES);
    let want = clippy_findings(&cargo, &root);
    assert!(
        want.iter().any(|k| k.0 == "beta/src/lib.rs"),
        "the crate after the failing one is checked: {want:?}"
    );
    assert_eq!(rasp_findings(&root), want);
}

#[test]
fn lint_fix_matches_cargo_clippy_fix() {
    let Some(cargo) = cargo() else {
        return;
    };
    let (_expected_dir, expected) = project("fix-expected");
    drop(official(
        &cargo,
        &expected,
        &[
            "clippy",
            "--workspace",
            "--all-targets",
            "--message-format=json",
            "--fix",
            "--allow-dirty",
            "--allow-staged",
            "--allow-no-vcs",
        ],
    ));
    let (_dir, root) = project("fix");
    drop(rasp(&root, &["lint", "--fix", "."]));
    let mut changed = 0;
    for (rel, original) in FILES {
        let got = std::fs::read_to_string(root.join(rel)).unwrap();
        changed += usize::from(got != *original);
        assert_eq!(
            got,
            std::fs::read_to_string(expected.join(rel)).unwrap(),
            "{rel} differs from cargo clippy --fix"
        );
    }
    assert!(changed > 0, "clippy fixed something");
}
