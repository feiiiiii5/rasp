use std::path::Path;
use std::process::{Command, Output};

use serde_json::Value;

const BOM: &str = "\u{feff}";

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn rasp(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(args)
        .current_dir(dir)
        .env("NO_COLOR", "1")
        .env("RASP_TOOLS_DIR", dir.join(".tools"))
        .env("RASP_CACHE_DIR", dir.join(".cache"))
        .env_remove("GITHUB_ACTIONS")
        .output()
        .unwrap()
}

fn report(out: &Output) -> String {
    format!("{}{}", text(&out.stdout), text(&out.stderr))
}

fn project(files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let status = Command::new("git")
        .args(["init", "-q"])
        .current_dir(dir.path())
        .status()
        .unwrap();
    assert!(status.success());
    for (rel, body) in files {
        let path = dir.path().join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, format!("{BOM}{body}")).unwrap();
    }
    dir
}

#[test]
fn workspaces_read_manifests_that_start_with_a_bom() {
    let dir = project(&[
        (
            "package.json",
            r#"{"name":"root","private":true,"workspaces":["packages/*"]}"#,
        ),
        (
            "packages/a/package.json",
            r#"{"name":"a","version":"1.0.0"}"#,
        ),
        ("Cargo.toml", "[workspace]\nmembers = [\"crates/c\"]\n"),
        (
            "crates/c/Cargo.toml",
            "[package]\nname = \"c\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        ),
        ("pnpm-workspace.yaml", "packages:\n  - \"packages/*\"\n"),
    ]);
    let out = rasp(dir.path(), &["workspaces", "--json"]);
    assert_eq!(out.status.code(), Some(0), "{}", report(&out));
    let value: Value = serde_json::from_str(&text(&out.stdout)).unwrap();
    let names: Vec<&str> = value["packages"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|m| m["name"].as_str())
        .collect();
    assert!(names.contains(&"a"), "{names:?}");
    assert!(names.contains(&"c"), "{names:?}");
}

#[test]
fn deadcode_reads_a_package_json_that_starts_with_a_bom() {
    let dir = project(&[
        (
            "package.json",
            r#"{"name":"app","main":"index.js","dependencies":{"left-pad":"1.0.0"}}"#,
        ),
        ("index.js", "export const x = 1;\n"),
    ]);
    let out = rasp(dir.path(), &["deadcode"]);
    let shown = report(&out);
    assert!(shown.contains("left-pad"), "{shown}");
    assert!(!shown.contains("index.js"), "{shown}");
}

#[test]
fn schema_validate_checks_files_that_start_with_a_bom() {
    let dir = project(&[
        (
            "config.schema.json",
            r#"{"type":"object","properties":{"a":{"type":"number"}}}"#,
        ),
        (
            "data.json",
            r#"{"$schema":"./config.schema.json","a":"text"}"#,
        ),
    ]);
    let out = rasp(dir.path(), &["schema", "validate"]);
    assert_eq!(out.status.code(), Some(1), "{}", report(&out));
    assert!(
        text(&out.stdout).contains("is not of type"),
        "{}",
        report(&out)
    );
}

#[test]
fn rasp_toml_with_a_bom_is_honored() {
    let dir = project(&[("rasp.toml", "[rules]\ntrailing-whitespace = \"off\"\n")]);
    std::fs::write(dir.path().join("notes.txt"), "hello \n").unwrap();
    let out = rasp(dir.path(), &["check", "notes.txt"]);
    assert_eq!(out.status.code(), Some(0), "{}", report(&out));
}

#[test]
fn hooks_migrate_reads_a_package_json_that_starts_with_a_bom() {
    let dir = project(&[
        (
            "package.json",
            r#"{"name":"app","lint-staged":{"*.js":"prettier --write"}}"#,
        ),
        (".husky/pre-commit", "npx lint-staged\n"),
    ]);
    let out = rasp(dir.path(), &["hooks", "migrate"]);
    assert_eq!(out.status.code(), Some(0), "{}", report(&out));
    assert!(
        text(&out.stdout).contains("lint-staged"),
        "{}",
        report(&out)
    );
}

#[test]
fn fmt_reads_prettier_settings_from_a_package_json_that_starts_with_a_bom() {
    let dir = project(&[(
        "package.json",
        "{\n  \"name\": \"app\",\n  \"prettier\": {\n    \"semi\": false\n  }\n}\n",
    )]);
    std::fs::write(dir.path().join("index.js"), "export const x = 1\n").unwrap();
    let out = rasp(dir.path(), &["fmt", "--check", "."]);
    assert_eq!(out.status.code(), Some(0), "{}", report(&out));
}
