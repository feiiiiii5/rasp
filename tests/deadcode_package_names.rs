#![cfg(feature = "js")]

#[path = "support/knip.rs"]
mod knip;

use std::process::Command;

use knip::knip_parity;

fn write(root: &std::path::Path, files: &[(&str, &str)]) {
    for (rel, text) in files {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
}

fn deadcode(root: &std::path::Path, args: &[&str]) -> (String, String, Option<i32>) {
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .arg("deadcode")
        .args(args)
        .current_dir(root)
        .env("NO_COLOR", "1")
        .output()
        .unwrap();
    (
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
        output.status.code(),
    )
}

#[test]
fn fix_keeps_commitizen_and_the_adapter_that_the_manifest_names() {
    for path in ["@acme/commit-style", "./node_modules/@acme/commit-style"] {
        let dir = tempfile::tempdir().unwrap();
        let manifest = format!(
            "{{\"name\":\"shop\",\"main\":\"index.js\",\"config\":{{\"commitizen\":{{\"path\":\"{path}\"}}}},\"devDependencies\":{{\"@acme/commit-style\":\"1.0.0\",\"commitizen\":\"4.0.0\",\"left-pad\":\"1.0.0\"}}}}\n"
        );
        write(
            dir.path(),
            &[
                ("package.json", &manifest),
                (
                    "node_modules/left-pad/package.json",
                    "{\"name\":\"left-pad\"}\n",
                ),
                ("index.js", "export const total = 1;\n"),
            ],
        );
        drop(deadcode(dir.path(), &["--fix"]));
        let text = std::fs::read_to_string(dir.path().join("package.json")).unwrap();
        let manifest: serde_json::Value = serde_json::from_str(&text).unwrap();
        let kept: Vec<&String> = manifest["devDependencies"]
            .as_object()
            .unwrap()
            .keys()
            .collect();
        assert_eq!(kept, ["@acme/commit-style", "commitizen"], "{path}");
    }
}

#[test]
fn matches_knip_on_tools_named_by_package() {
    knip_parity("js-named-tools");
}

#[test]
fn matches_knip_on_packages_named_in_manifest_fields() {
    knip_parity("js-manifest-fields");
}

#[test]
fn matches_knip_on_unquoted_style_imports() {
    knip_parity("js-style-imports");
}

#[test]
fn matches_knip_on_imports_in_comments() {
    knip_parity("js-comment-imports");
}
