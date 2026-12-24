#![cfg(all(feature = "js", feature = "python"))]

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;

fn tool(env: &str, names: &[&str]) -> PathBuf {
    if let Some(path) = std::env::var_os(env) {
        return PathBuf::from(path);
    }
    std::env::var_os("PATH")
        .map_or_default(|paths| std::env::split_paths(&paths).collect::<Vec<_>>())
        .into_iter()
        .flat_map(|dir| names.iter().map(move |name| dir.join(name)))
        .find(|path| path.is_file())
        .unwrap_or_else(|| {
            panic!(
                "{} must be installed to run the deadcode parity tests",
                names[0]
            )
        })
}

fn rasp() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_rasp"))
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy(&entry.path(), &target);
        } else {
            _ = std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn fixture(name: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/deadcode")
        .join(name);
    copy(&source, dir.path());
    dir
}

fn run(program: &Path, args: &[&str], cwd: &Path) -> Output {
    Command::new(program)
        .args(args)
        .current_dir(cwd)
        .output()
        .unwrap()
}

fn issues(value: &Value) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for row in value["issues"].as_array().unwrap() {
        let file = row["file"].as_str().unwrap();
        for (key, list) in row.as_object().unwrap() {
            let Some(list) = list.as_array() else {
                continue;
            };
            for item in list {
                _ = out.insert(format!("{file} {key} {item}"));
            }
        }
    }
    out
}

fn knip_parity(name: &str) {
    knip_parity_with(name, &[]);
}

fn knip_parity_with(name: &str, installed: &[(&str, &str)]) {
    let knip = tool("RASP_PARITY_KNIP", &["knip", "knip.cmd"]);
    let dir = fixture(name);
    let full = fixture(name);
    for (package, manifest) in installed {
        let target = full.path().join("node_modules").join(package);
        std::fs::create_dir_all(&target).unwrap();
        std::fs::write(target.join("package.json"), manifest).unwrap();
    }
    let theirs = run(&knip, &["--no-progress", "--reporter", "json"], full.path());
    let ours = run(
        &rasp(),
        &["deadcode", "--lang", "js", "--reporter", "json"],
        dir.path(),
    );
    let theirs: Value = serde_json::from_slice(&theirs.stdout).unwrap();
    let ours: Value = serde_json::from_slice(&ours.stdout).unwrap();
    let theirs = issues(&theirs);
    let ours = issues(&ours["js"]);
    assert!(!theirs.is_empty(), "knip found nothing in {name}");
    assert_eq!(
        ours.difference(&theirs).collect::<Vec<_>>(),
        Vec::<&String>::new(),
        "reported by rasp only"
    );
    assert_eq!(
        theirs.difference(&ours).collect::<Vec<_>>(),
        Vec::<&String>::new(),
        "reported by knip only"
    );
}

#[test]
fn matches_knip_on_a_single_package() {
    knip_parity("js-basic");
}

#[test]
fn matches_knip_on_a_monorepo() {
    knip_parity_with(
        "js-mono",
        &[
            (
                "next",
                r#"{"name":"next","bin":{"next":"cli.js"},"peerDependencies":{"react":"*"}}"#,
            ),
            ("turbo", r#"{"name":"turbo","bin":{"turbo":"cli.js"}}"#),
        ],
    );
}

#[test]
fn matches_knip_on_framework_files() {
    knip_parity("js-framework-routes");
}

#[test]
fn matches_knip_on_framework_settings() {
    knip_parity("js-framework-settings");
}

fn lines(output: &Output) -> BTreeSet<String> {
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(|line| line.replace('\\', "/"))
        .filter(|line| !line.trim().is_empty())
        .collect()
}

#[test]
fn matches_knip_on_tools_used_without_an_import() {
    knip_parity("js-implied-tools");
}

#[test]
fn matches_vulture() {
    let vulture = tool("RASP_PARITY_VULTURE", &["vulture", "vulture.exe"]);
    let dir = fixture("py-basic");
    for args in [
        &["."][..],
        &[".", "--min-confidence", "80"][..],
        &[".", "--sort-by-size"][..],
    ] {
        let theirs = run(&vulture, args, dir.path());
        let mut ours_args = vec!["deadcode", "--lang", "python", "--no-deps"];
        ours_args.extend_from_slice(args);
        let ours = run(&rasp(), &ours_args, dir.path());
        assert_eq!(lines(&ours), lines(&theirs), "vulture {args:?}");
        assert_eq!(theirs.status.code(), Some(3));
    }
}

#[test]
fn reports_python_dependency_issues() {
    let dir = fixture("py-basic");
    let out = run(&rasp(), &["deadcode", "--lang", "python"], dir.path());
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        text.contains("DEP001 'yaml' imported but missing"),
        "{text}"
    );
    assert!(
        text.contains("DEP002 'click' defined as a dependency but not used"),
        "{text}"
    );
    assert!(!text.contains("'requests'"), "{text}");
}

#[test]
fn reports_and_fixes_unused_rust_dependencies() {
    let dir = fixture("rust-basic");
    let out = run(
        &rasp(),
        &["deadcode", "--lang", "rust", "--reporter", "compact"],
        dir.path(),
    );
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        text.contains("'serde'") && text.contains("'tempfile'"),
        "{text}"
    );
    assert!(
        !text.contains("'anyhow'") && !text.contains("'regex-lite'"),
        "{text}"
    );
    assert_eq!(out.status.code(), Some(1));
    let fixed = run(
        &rasp(),
        &["deadcode", "--lang", "rust", "--fix"],
        dir.path(),
    );
    assert!(fixed.status.success());
    let manifest = std::fs::read_to_string(dir.path().join("Cargo.toml")).unwrap();
    assert!(
        !manifest.contains("serde")
            && !manifest.contains("tempfile")
            && manifest.contains("anyhow"),
        "{manifest}"
    );
}

#[test]
fn matches_knip_on_component_props() {
    knip_parity("js-svelte-props");
}

#[test]
fn fixes_unused_js_exports_and_dependencies() {
    let dir = fixture("js-basic");
    let package = dir.path().join("node_modules/left-pad");
    std::fs::create_dir_all(&package).unwrap();
    std::fs::write(package.join("package.json"), r#"{"name":"left-pad"}"#).unwrap();
    let fixed = run(
        &rasp(),
        &["deadcode", "--lang", "js", "--fix", "--allow-remove-files"],
        dir.path(),
    );
    assert!(
        fixed.status.success(),
        "{}",
        String::from_utf8_lossy(&fixed.stderr)
    );
    assert!(!dir.path().join("src/orphan.ts").exists());
    let util = std::fs::read_to_string(dir.path().join("src/util.ts")).unwrap();
    assert!(
        util.contains("\nfunction unusedFn()") && util.contains("export function used"),
        "{util}"
    );
    let manifest = std::fs::read_to_string(dir.path().join("package.json")).unwrap();
    assert!(
        !manifest.contains("left-pad") && manifest.contains("lodash"),
        "{manifest}"
    );
}
