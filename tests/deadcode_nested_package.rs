use std::path::Path;
use std::process::Command;

fn write(root: &Path, files: &[(&str, &str)]) {
    for (rel, text) in files {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
}

fn unused_files(files: &[(&str, &str)]) -> Vec<String> {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), files);
    listed(dir.path(), "files")
}

fn listed(root: &Path, kind: &str) -> Vec<String> {
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["deadcode", "--reporter", "json"])
        .current_dir(root)
        .output()
        .unwrap();
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let mut names: Vec<String> = report["js"]["issues"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|issue| issue[kind].as_array().unwrap())
        .map(|found| found["name"].as_str().unwrap().to_owned())
        .collect();
    names.sort();
    names
}

const ROOT: &str = r#"{"private":true,"main":"src/index.js"}"#;

#[test]
fn a_nested_package_outside_the_workspaces_is_a_project_of_its_own() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        &[
            ("package.json", ROOT),
            ("src/index.js", "import '../packages/admin/src/shared';\n"),
            ("src/old.js", "console.log('old');\n"),
            (
                "packages/admin/package.json",
                r#"{"private":true,"scripts":{"build":"vite build"},"dependencies":{"axios":"1.0.0"}}"#,
            ),
            ("packages/admin/src/app.js", "import 'axios';\n"),
            ("packages/admin/src/shared.js", "export const shared = 1;\n"),
        ],
    );
    assert_eq!(listed(dir.path(), "files"), ["src/old.js"]);
    assert_eq!(listed(dir.path(), "exports"), [""; 0]);
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["deadcode", "--fix", "--allow-remove-files"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(!dir.path().join("src/old.js").exists(), "{output:?}");
    assert!(dir.path().join("packages/admin/src/app.js").exists());
}

#[test]
fn a_package_file_that_only_sets_the_module_type_starts_no_project() {
    let unused = unused_files(&[
        ("package.json", ROOT),
        ("src/index.js", "console.log(1);\n"),
        ("src/modern/package.json", r#"{"type":"module"}"#),
        ("src/modern/old.js", "console.log(2);\n"),
    ]);
    assert_eq!(unused, ["src/modern/old.js"]);
}

#[test]
fn a_workspace_is_checked_with_the_root() {
    let unused = unused_files(&[
        (
            "package.json",
            r#"{"private":true,"workspaces":["packages/*"]}"#,
        ),
        (
            "packages/admin/package.json",
            r#"{"name":"admin","main":"src/index.js","scripts":{"build":"vite build"}}"#,
        ),
        ("packages/admin/src/index.js", "console.log(1);\n"),
        ("packages/admin/src/old.js", "console.log(2);\n"),
    ]);
    assert_eq!(unused, ["packages/admin/src/old.js"]);
}
