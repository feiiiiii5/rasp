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
fn a_tsconfig_that_extends_a_file_in_node_modules_uses_its_package() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        &[
            (
                "package.json",
                "{\"name\":\"tool\",\"main\":\"index.ts\",\"devDependencies\":{\"@styled/settings\":\"1.0.0\",\"idle-lib\":\"1.0.0\"}}\n",
            ),
            (
                "tsconfig.json",
                "{\"extends\":\"./node_modules/@styled/settings/base.json\"}\n",
            ),
            ("index.ts", "export const one = 1;\n"),
        ],
    );
    let (out, err, _) = deadcode(dir.path(), &["--reporter", "json"]);
    assert!(!out.contains("@styled/settings"), "{out}{err}");
    assert!(out.contains("idle-lib"), "{out}{err}");
}

#[test]
fn a_relative_jsx_import_source_uses_its_runtime_file() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        &[
            (
                "package.json",
                "{\"name\":\"views\",\"main\":\"src/index.tsx\"}\n",
            ),
            (
                "src/index.tsx",
                "/** @jsxImportSource ./view */\nexport const one = <b />;\n",
            ),
            (
                "src/view/jsx-runtime.ts",
                "import { inner } from '../inner';\nexport const jsx = inner;\n",
            ),
            ("src/inner.ts", "export const inner = 1;\n"),
            ("src/idle.ts", "export const idle = 1;\n"),
        ],
    );
    let (out, err, _) = deadcode(dir.path(), &["--reporter", "json"]);
    for used in ["./view", "src/view/jsx-runtime.ts", "src/inner.ts"] {
        assert!(!out.contains(used), "{used}: {out}{err}");
    }
    assert!(out.contains("src/idle.ts"), "{out}{err}");
}

#[test]
fn matches_knip_on_dependencies_named_in_configs() {
    knip_parity("js-config-dependencies");
}

#[test]
fn matches_knip_on_files_named_in_configs() {
    knip_parity("js-config-inputs");
}

#[test]
fn matches_knip_on_config_flags() {
    knip_parity("js-config-args");
}

#[test]
fn matches_knip_on_files_named_in_json_configs() {
    knip_parity("js-json-config-files");
}
