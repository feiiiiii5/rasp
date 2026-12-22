use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const CONFIG: &str = "type Level = \"error\" | \"off\";\nconst rules: Record<string, Level> = { eqeqeq: \"error\" };\nexport default { rules };\n";

const SOURCE: &str = "export const same = (a: number, b: number): boolean => a == b;\n";

fn project(files: &[(&str, &str)]) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    std::fs::create_dir_all(root.join(".git")).unwrap();
    for (rel, text) in files {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    (dir, root)
}

fn rasp(root: &Path, args: &[&str], path: Option<&Path>, cache: Option<&Path>) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_rasp"));
    _ = command
        .args(args)
        .current_dir(root)
        .env_remove("GITHUB_ACTIONS")
        .env("NO_COLOR", "1");
    _ = match cache {
        Some(cache) => command
            .env("RASP_CACHE_DIR", cache)
            .env_remove("RASP_NO_CACHE"),
        None => command.env("RASP_NO_CACHE", "1"),
    };
    if let Some(path) = path {
        _ = command.env("PATH", path);
    }
    command.output().unwrap()
}

fn printed(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

fn node_strips_types() -> bool {
    let version = Command::new("node")
        .arg("--version")
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned());
    let parts: Vec<u32> = version
        .as_deref()
        .unwrap_or_default()
        .trim_start_matches('v')
        .split('.')
        .filter_map(|part| part.parse().ok())
        .collect();
    let found = match parts.as_slice() {
        [major, minor, ..] => *major > 22 || (*major == 22 && *minor >= 18),
        _ => false,
    };
    assert!(
        found || std::env::var_os("CI").is_none(),
        "node 22.18 or newer must be on PATH in CI, found {version:?}"
    );
    found
}

#[test]
fn a_typescript_config_turns_rules_on() {
    if !node_strips_types() {
        return;
    }
    let (_dir, root) = project(&[("oxlint.config.ts", CONFIG), ("index.ts", SOURCE)]);
    let output = rasp(&root, &["lint", "index.ts"], None, None);
    let text = printed(&output);
    assert!(text.contains("oxlint/eslint/eqeqeq"), "{text}");
    assert!(!text.contains("JS runtime not available"), "{text}");
    assert_eq!(output.status.code(), Some(1), "{text}");
}

#[test]
fn without_a_runtime_a_typescript_config_fails_the_run() {
    let empty = tempfile::tempdir().unwrap();
    let (_dir, root) = project(&[
        ("oxlint.config.ts", CONFIG),
        ("index.ts", "export const one = 1;\n"),
        ("tool.py", "VALUE = 1\n"),
    ]);
    let output = rasp(&root, &["lint", "."], Some(empty.path()), None);
    let text = printed(&output);
    assert!(text.contains("oxlint.config.ts"), "{text}");
    assert!(text.contains("Node.js 22.18"), "{text}");
    assert!(text.contains(".oxlintrc.json"), "{text}");
    assert_eq!(output.status.code(), Some(2), "{text}");
}

const BROKEN: &[(&str, &str)] = &[
    (
        "oxlint.config.ts",
        "import preset from \"missing-preset\";\nexport default preset;\n",
    ),
    ("index.ts", "export const one = 1;\n"),
    ("tool.py", "import os\n"),
];

#[test]
fn a_config_that_cannot_load_keeps_the_other_findings_and_is_reported_once() {
    let empty = tempfile::tempdir().unwrap();
    let runtimes = [Some(empty.path()), None];
    for path in runtimes
        .into_iter()
        .filter(|path| path.is_some() || node_strips_types())
    {
        let (_dir, root) = project(BROKEN);
        let output = rasp(&root, &["lint", "."], path, None);
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(2), "{stdout}{stderr}");
        assert!(stdout.contains("ruff/F401"), "{stdout}");
        assert!(
            stdout.contains("incomplete: oxlint could not run"),
            "{stdout}"
        );
        assert!(!stdout.contains("filesChecked"), "{stdout}");
        assert!(!stdout.contains("oxlint configuration file"), "{stdout}");
        assert_eq!(
            stderr
                .matches("rasp: oxlint failed: Failed to parse oxlint configuration file.")
                .count(),
            1,
            "{stderr}"
        );

        let output = rasp(&root, &["lint", "--output-format", "json", "."], path, None);
        let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(output.status.code(), Some(2), "{report}");
        assert_eq!(report["summary"]["complete"], false, "{report}");
        assert_eq!(report["failed"].as_array().unwrap().len(), 1, "{report}");
        assert_eq!(report["failed"][0]["tool"], "oxlint", "{report}");
        assert_eq!(report["failed"][0]["problem"], "failed", "{report}");
        assert_eq!(report["diagnostics"][0]["rule"], "ruff/F401", "{report}");

        let file = root.join("report.json");
        let output = rasp(
            &root,
            &["lint", "-o", "report.json", "--output-format", "json", "."],
            path,
            None,
        );
        assert_eq!(output.status.code(), Some(2), "{}", printed(&output));
        let written: serde_json::Value =
            serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
        assert_eq!(written["failed"], report["failed"]);
        assert_eq!(written["diagnostics"], report["diagnostics"]);
    }
}

#[test]
fn a_pipeline_lint_step_keeps_the_other_findings_when_the_config_cannot_load() {
    let empty = tempfile::tempdir().unwrap();
    let (_dir, root) = project(BROKEN);
    let output = rasp(&root, &["run", "lint"], Some(empty.path()), None);
    let text = printed(&output);
    assert!(!output.status.success(), "{text}");
    assert!(text.contains("ruff/F401"), "{text}");
    assert!(!text.contains("filesChecked"), "{text}");
}

#[cfg(unix)]
#[test]
fn an_evaluated_config_is_cached_until_it_changes() {
    use std::os::unix::fs::PermissionsExt as _;

    if !node_strips_types() {
        return;
    }
    let node = Command::new("sh")
        .args(["-c", "command -v node"])
        .output()
        .unwrap();
    let node = String::from_utf8_lossy(&node.stdout).trim().to_owned();
    let bin = tempfile::tempdir().unwrap();
    let calls = bin.path().join("calls");
    let wrapper = bin.path().join("node");
    std::fs::write(
        &wrapper,
        format!(
            "#!/bin/sh\necho x >> '{}'\nexec '{node}' \"$@\"\n",
            calls.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let (_dir, root) = project(&[("oxlint.config.ts", CONFIG), ("index.ts", SOURCE)]);
    let count = || {
        std::fs::read_to_string(&calls)
            .unwrap_or_default()
            .lines()
            .count()
    };
    let lint = || {
        let output = rasp(
            &root,
            &["lint", "index.ts"],
            Some(bin.path()),
            Some(cache.path()),
        );
        let text = printed(&output);
        assert!(text.contains("oxlint/eslint/eqeqeq"), "{text}");
    };
    lint();
    assert_eq!(count(), 1);
    lint();
    assert_eq!(count(), 1, "the second run reused the evaluated config");
    std::fs::write(
        root.join("oxlint.config.ts"),
        CONFIG.replace(
            "eqeqeq: \"error\"",
            "eqeqeq: \"error\", \"no-debugger\": \"off\"",
        ),
    )
    .unwrap();
    lint();
    assert_eq!(count(), 2, "an edited config is evaluated again");
}

fn lint_reports_eqeqeq(root: &Path, cache: &Path) -> bool {
    let output = rasp(root, &["lint", "index.ts"], None, Some(cache));
    let text = printed(&output);
    assert!(!text.contains("Failed"), "{text}");
    text.contains("oxlint/eslint/eqeqeq")
}

#[test]
fn an_edited_import_of_the_config_is_seen_on_the_next_run() {
    if !node_strips_types() {
        return;
    }
    let cache = tempfile::tempdir().unwrap();
    let (_dir, root) = project(&[
        (
            "oxlint.config.ts",
            "import base from \"./base.ts\";\nexport default base;\n",
        ),
        (
            "base.ts",
            "export default { rules: { eqeqeq: \"error\" } };\n",
        ),
        ("index.ts", SOURCE),
    ]);
    assert!(lint_reports_eqeqeq(&root, cache.path()));
    assert!(lint_reports_eqeqeq(&root, cache.path()));
    std::fs::write(
        root.join("base.ts"),
        "export default { rules: { eqeqeq: \"off\" } };\n",
    )
    .unwrap();
    assert!(
        !lint_reports_eqeqeq(&root, cache.path()),
        "the rule base.ts turned off stays off"
    );
}

#[test]
fn an_edited_shared_preset_is_seen_on_the_next_run() {
    if !node_strips_types() {
        return;
    }
    let cache = tempfile::tempdir().unwrap();
    let (_dir, root) = project(&[
        (
            "oxlint.config.ts",
            "import preset from \"@acme/oxlint-config\";\nexport default preset;\n",
        ),
        (
            "node_modules/@acme/oxlint-config/package.json",
            "{ \"name\": \"@acme/oxlint-config\", \"type\": \"module\", \"exports\": \"./index.js\" }\n",
        ),
        (
            "node_modules/@acme/oxlint-config/index.js",
            "export default { rules: { eqeqeq: \"error\" } };\n",
        ),
        ("index.ts", SOURCE),
    ]);
    assert!(lint_reports_eqeqeq(&root, cache.path()));
    std::fs::write(
        root.join("node_modules/@acme/oxlint-config/index.js"),
        "export default { rules: { eqeqeq: \"off\" } };\n",
    )
    .unwrap();
    assert!(!lint_reports_eqeqeq(&root, cache.path()));
}

#[cfg(unix)]
#[test]
fn a_reinstalled_preset_is_seen_through_the_lockfile() {
    if !node_strips_types() {
        return;
    }
    let cache = tempfile::tempdir().unwrap();
    let (_dir, root) = project(&[
        (
            "oxlint.config.ts",
            "import preset from \"@acme/oxlint-config\";\nexport default preset;\n",
        ),
        ("pnpm-lock.yaml", "preset: 1.0.0\n"),
        (
            "node_modules/.pnpm/one/package.json",
            "{ \"name\": \"@acme/oxlint-config\", \"type\": \"module\", \"exports\": \"./index.js\" }\n",
        ),
        (
            "node_modules/.pnpm/one/index.js",
            "export default { rules: { eqeqeq: \"error\" } };\n",
        ),
        (
            "node_modules/.pnpm/two/package.json",
            "{ \"name\": \"@acme/oxlint-config\", \"type\": \"module\", \"exports\": \"./index.js\" }\n",
        ),
        (
            "node_modules/.pnpm/two/index.js",
            "export default { rules: { eqeqeq: \"off\" } };\n",
        ),
        ("index.ts", SOURCE),
    ]);
    let link = root.join("node_modules/@acme/oxlint-config");
    std::fs::create_dir_all(link.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(root.join("node_modules/.pnpm/one"), &link).unwrap();
    assert!(lint_reports_eqeqeq(&root, cache.path()));
    std::fs::remove_file(&link).unwrap();
    std::os::unix::fs::symlink(root.join("node_modules/.pnpm/two"), &link).unwrap();
    std::fs::write(root.join("pnpm-lock.yaml"), "preset: 2.0.0\n").unwrap();
    assert!(!lint_reports_eqeqeq(&root, cache.path()));
}
