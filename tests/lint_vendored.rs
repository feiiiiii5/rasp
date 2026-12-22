#![cfg(all(unix, feature = "js"))]

use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;

const C_SOURCE: &str = "int size(int *p) {\n  return sizeof(p) / sizeof(int *);\n}\n";
const SHELL: &str = "#!/bin/sh\necho $1\n";
const SCRIPT: &str = "debugger;\n";

fn project(config: Option<&str>) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let root = dir.path();
    std::fs::create_dir_all(root.join(".git")).unwrap_or_else(|error| panic!("{error}"));
    let mut files = Vec::new();
    for folder in ["src", "vendor/lib", "third_party/zlib"] {
        files.push((format!("{folder}/a.c"), C_SOURCE));
        files.push((format!("{folder}/x.sh"), SHELL));
        files.push((format!("{folder}/x.js"), SCRIPT));
    }
    if let Some(config) = config {
        files.push(("rasp.toml".to_owned(), config));
    }
    for (rel, text) in files {
        let path = root.join(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap_or_else(|error| panic!("{error}"));
        }
        std::fs::write(path, text).unwrap_or_else(|error| panic!("{error}"));
    }
    dir
}

fn fake(dir: &Path, name: &str, output: &str) -> PathBuf {
    let path = dir.join(name);
    let log = dir.join(format!("{name}.log"));
    let script = format!(
        "#!/bin/sh\nfor arg in \"$@\"; do echo \"$arg\" >> '{}'; done\necho '{output}'\nexit 0\n",
        log.display()
    );
    std::fs::write(&path, script).unwrap_or_else(|error| panic!("{error}"));
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
        .unwrap_or_else(|error| panic!("{error}"));
    path
}

struct Run {
    handed: Vec<String>,
    found: Vec<String>,
}

fn lint(root: &Path, paths: &[&str], fakes: &Path) -> Run {
    let tidy = fake(fakes, "clang-tidy", "");
    let shellcheck = fake(fakes, "shellcheck", "{\"comments\":[]}");
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["lint", "--output-format", "json"])
        .args(paths)
        .current_dir(root)
        .env("RASP_CLANG_TIDY", &tidy)
        .env("RASP_SHELLCHECK", &shellcheck)
        .env("RASP_NO_CACHE", "1")
        .env_remove("GITHUB_ACTIONS")
        .output()
        .unwrap_or_else(|error| panic!("{error}"));
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
        panic!(
            "rasp lint printed invalid JSON ({error}): {}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    });
    let mut handed: Vec<String> = ["clang-tidy", "shellcheck"]
        .iter()
        .flat_map(|name| {
            std::fs::read_to_string(fakes.join(format!("{name}.log")))
                .unwrap_or_default()
                .lines()
                .filter(|arg| {
                    Path::new(arg)
                        .extension()
                        .is_some_and(|ext| ext == "c" || ext == "sh")
                })
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .collect();
    handed.sort();
    let mut found: Vec<String> = value["diagnostics"]
        .as_array()
        .map_or_default(|diagnostics| {
            diagnostics
                .iter()
                .filter_map(|d| d["path"].as_str().map(str::to_owned))
                .collect()
        });
    found.sort();
    found.dedup();
    Run { handed, found }
}

fn fakes() -> tempfile::TempDir {
    tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"))
}

#[test]
fn clang_tidy_and_shellcheck_are_not_handed_vendored_files() {
    let dir = project(None);
    let tools = fakes();
    let run = lint(dir.path(), &[], tools.path());
    assert_eq!(run.handed, ["src/a.c", "src/x.sh"]);
}

#[test]
fn oxlint_skips_vendored_folders() {
    let dir = project(None);
    let tools = fakes();
    let run = lint(dir.path(), &[], tools.path());
    assert_eq!(run.found, ["src/x.js"]);
}

#[test]
fn the_vendored_switch_lints_every_engine_in_vendored_folders() {
    let dir = project(Some("[files]\nvendored = true\n"));
    let tools = fakes();
    let run = lint(dir.path(), &[], tools.path());
    assert_eq!(
        run.handed,
        [
            "src/a.c",
            "src/x.sh",
            "third_party/zlib/a.c",
            "third_party/zlib/x.sh",
            "vendor/lib/a.c",
            "vendor/lib/x.sh"
        ]
    );
    assert_eq!(
        run.found,
        ["src/x.js", "third_party/zlib/x.js", "vendor/lib/x.js"]
    );
}

#[test]
fn a_vendored_folder_or_file_named_on_the_command_line_is_linted() {
    let dir = project(None);
    let tools = fakes();
    let run = lint(dir.path(), &["vendor/lib"], tools.path());
    assert_eq!(run.handed, ["vendor/lib/a.c", "vendor/lib/x.sh"]);
    assert_eq!(run.found, ["vendor/lib/x.js"]);
    let tools = fakes();
    let run = lint(dir.path(), &["third_party/zlib/x.js"], tools.path());
    assert_eq!(run.found, ["third_party/zlib/x.js"]);
}
