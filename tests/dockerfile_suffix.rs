use std::path::Path;
use std::process::{Command, Output};

const IMAGE: &str = "# syntax=docker/dockerfile:1\n\nFROM alpine:3.20\nADD a.txt /a\n";
const SUFFIXES: [&str; 7] = ["c", "go", "java", "php", "proto", "sh", "tf"];

fn rasp(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(args)
        .env("RASP_CACHE_DIR", root.join("cache"))
        .current_dir(root)
        .output()
        .unwrap()
}

#[test]
fn a_dockerfile_named_after_a_language_is_no_source_code() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    for suffix in SUFFIXES {
        std::fs::write(root.join(format!("Dockerfile.{suffix}")), IMAGE).unwrap();
    }
    let output = rasp(root, &["fmt"]);
    let shown = String::from_utf8_lossy(&output.stdout) + String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "{shown}");
    for suffix in SUFFIXES {
        let after = std::fs::read_to_string(root.join(format!("Dockerfile.{suffix}"))).unwrap();
        assert_eq!(after, IMAGE, "Dockerfile.{suffix}");
    }

    let output = rasp(root, &["lint", "--output-format", "json"]);
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let mut found: Vec<(&str, &str)> = report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|found| {
            (
                found["path"].as_str().unwrap(),
                found["rule"].as_str().unwrap(),
            )
        })
        .collect();
    found.sort_unstable();
    let expected = SUFFIXES.map(|suffix| (format!("Dockerfile.{suffix}"), "hadolint/DL3020"));
    let expected: Vec<(&str, &str)> = expected.iter().map(|(p, r)| (p.as_str(), *r)).collect();
    assert_eq!(found, expected, "{report}");
    assert!(report["failed"].as_array().unwrap().is_empty(), "{report}");
}

#[test]
fn python_code_named_dockerfile_is_no_image() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    let code = "from os import path\n\nprint(path)\n";
    std::fs::write(root.join("Dockerfile.py"), code).unwrap();
    let output = rasp(root, &["lint"]);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
}

#[test]
fn source_code_named_dockerfile_is_still_formatted() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    for (name, before, after) in [
        (
            "Dockerfile.go",
            "package a\nvar FROM=1\n",
            "package a\n\nvar FROM = 1\n",
        ),
        (
            "Dockerfile.java",
            "class Dockerfile { int a; }\n",
            "class Dockerfile {\n  int a;\n}\n",
        ),
    ] {
        std::fs::write(root.join(name), before).unwrap();
        let output = rasp(root, &["fmt", name]);
        assert!(output.status.success(), "{output:?}");
        assert_eq!(std::fs::read_to_string(root.join(name)).unwrap(), after);
    }
}
