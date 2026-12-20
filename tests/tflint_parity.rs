use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

type Key = (String, u64, u64, String);

fn official() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("RASP_PARITY_TFLINT") {
        return Some(PathBuf::from(path));
    }
    assert!(
        std::env::var_os("CI").is_none(),
        "RASP_PARITY_TFLINT must point at the official tflint binary in CI"
    );
    None
}

const FILES: &[(&str, &str)] = &[
    (
        "main.tf",
        "variable \"unused\" {}\n\nresource \"null_resource\" \"x\" {\n  triggers = {\n    a = \"${var.region}\"\n  }\n}\n\nvariable \"region\" {\n  type = string\n}\n",
    ),
    (
        "modules/net/main.tf",
        "variable \"cidr\" {}\n\noutput \"id\" {\n  value = \"x\"\n}\n",
    ),
];

fn project(config: Option<&str>) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    _ = Command::new("git")
        .args(["init", "-q"])
        .current_dir(&root)
        .status()
        .unwrap();
    for (rel, text) in FILES {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    if let Some(config) = config {
        std::fs::write(root.join(".tflint.hcl"), config).unwrap();
    }
    (dir, root)
}

fn tflint_findings(tflint: &Path, root: &Path) -> BTreeSet<Key> {
    let mut command = Command::new(tflint);
    _ = command.args(["--recursive", "--format=json", "--force"]);
    if root.join(".tflint.hcl").is_file() {
        _ = command.arg(format!("--config={}", root.join(".tflint.hcl").display()));
    }
    let output = command.current_dir(root).output().unwrap();
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap_or_else(|e| {
        panic!(
            "tflint printed invalid JSON ({e}): {}",
            String::from_utf8_lossy(&output.stderr)
        )
    });
    report["issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|issue| {
            (
                issue["range"]["filename"]
                    .as_str()
                    .unwrap()
                    .replace('\\', "/"),
                issue["range"]["start"]["line"].as_u64().unwrap().max(1),
                issue["range"]["start"]["column"].as_u64().unwrap().max(1),
                format!("tflint/{}", issue["rule"]["name"].as_str().unwrap()),
            )
        })
        .collect()
}

fn rasp_findings(root: &Path) -> BTreeSet<Key> {
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["lint", "--output-format", "json", "."])
        .current_dir(root)
        .env_remove("RASP_TFLINT")
        .env_remove("GITHUB_ACTIONS")
        .output()
        .unwrap();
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
        .filter(|d| d["rule"].as_str().unwrap().starts_with("tflint/"))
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
fn lint_matches_tflint() {
    let Some(tflint) = official() else {
        return;
    };
    let (_dir, root) = project(None);
    let want = tflint_findings(&tflint, &root);
    assert!(
        want.iter()
            .any(|(_, _, _, rule)| rule == "tflint/terraform_deprecated_interpolation"),
        "{want:?}"
    );
    assert!(
        want.iter().any(|(path, ..)| path == "modules/net/main.tf"),
        "{want:?}"
    );
    assert_eq!(rasp_findings(&root), want);
}

#[test]
fn lint_reads_the_plugin_config() {
    let Some(tflint) = official() else {
        return;
    };
    let config = "plugin \"terraform\" {\n  enabled = true\n  preset  = \"all\"\n}\n\nrule \"terraform_typed_variables\" {\n  enabled = false\n}\n";
    let (_dir, root) = project(Some(config));
    let want = tflint_findings(&tflint, &root);
    assert!(
        want.iter()
            .any(|(_, _, _, rule)| rule == "tflint/terraform_documented_variables"),
        "the all preset is on: {want:?}"
    );
    assert!(
        want.iter()
            .all(|(_, _, _, rule)| rule != "tflint/terraform_typed_variables"),
        "{want:?}"
    );
    assert_eq!(rasp_findings(&root), want);
}

#[test]
fn a_module_that_does_not_parse_is_a_finding_and_the_rest_is_still_linted() {
    let Some(tflint) = official() else {
        return;
    };
    let (_dir, root) = project(None);
    std::fs::create_dir_all(root.join("fixtures")).unwrap();
    std::fs::write(root.join("fixtures/bad.tf"), "this is { not hcl\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["lint", "--output-format", "json", "."])
        .current_dir(&root)
        .env_remove("RASP_TFLINT")
        .env_remove("GITHUB_ACTIONS")
        .output()
        .unwrap();
    let shown = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(output.status.code(), Some(1), "{shown}");
    let found = rasp_findings(&root);
    assert!(
        found.contains(&(
            "fixtures/bad.tf".to_owned(),
            1,
            11,
            "tflint/error".to_owned()
        )),
        "{found:?}"
    );
    std::fs::remove_file(root.join("fixtures/bad.tf")).unwrap();
    let want = tflint_findings(&tflint, &root);
    assert!(!want.is_empty());
    assert!(want.is_subset(&found), "{want:?} {found:?}");
}
