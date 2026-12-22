use std::process::Command;

#[test]
fn a_project_without_supported_languages_has_nothing_to_report() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("README.md"), "# docs only\n").unwrap();
    std::fs::write(dir.path().join("config.yml"), "key: value\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["deadcode", "--reporter", "json"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "{}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("nothing to analyze"));
}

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

const NESTED: &[(&str, &str)] = &[
    (".gitignore", "ignored/\n"),
    (
        "web/package.json",
        "{\"name\":\"web\",\"private\":true,\"main\":\"src/index.ts\",\"dependencies\":{\"left-pad\":\"1.3.0\"}}\n",
    ),
    (
        "web/src/index.ts",
        "import { used } from './lib';\nconsole.log(used);\n",
    ),
    (
        "web/src/lib.ts",
        "export const used = 1;\nexport const unused = 2;\n",
    ),
    (
        "web/packages/ui/package.json",
        "{\"name\":\"ui\",\"dependencies\":{\"is-odd\":\"3.0.1\"}}\n",
    ),
    (
        "api/pyproject.toml",
        "[project]\nname = \"api\"\nversion = \"0.1.0\"\ndependencies = []\n",
    ),
    (
        "api/app.py",
        "def used():\n    return 1\n\n\ndef unused_handler():\n    return 2\n\n\nprint(used())\n",
    ),
    (
        "tools/cli/Cargo.toml",
        "[package]\nname = \"cli\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\nregex = \"1\"\n",
    ),
    ("tools/cli/src/main.rs", "fn main() {}\n"),
    (
        "ignored/package.json",
        "{\"name\":\"ignored\",\"dependencies\":{\"is-even\":\"1.0.0\"}}\n",
    ),
];

#[test]
fn projects_in_subfolders_are_found_when_the_root_has_no_manifest() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), NESTED);
    let (stdout, stderr, code) = deadcode(dir.path(), &[]);
    assert_eq!(code, Some(1), "{stdout}{stderr}");
    for expected in [
        "left-pad  web/package.json:",
        "unused  web/src/lib.ts:2:14",
        "api/app.py:5: unused function 'unused_handler'",
        "tools/cli/Cargo.toml:7: unused-dependency unused dependency 'regex'",
    ] {
        assert!(
            stdout.contains(expected),
            "missing {expected:?} in\n{stdout}"
        );
    }
    assert!(!stdout.contains("is-odd"), "{stdout}");
    assert!(!stdout.contains("is-even"), "{stdout}");
    assert!(!stderr.contains("nothing to analyze"), "{stderr}");
}

#[test]
fn lang_limits_discovery_to_the_languages_asked_for() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), NESTED);
    let (stdout, stderr, _) = deadcode(dir.path(), &["--lang", "rust"]);
    assert!(
        stdout.contains("tools/cli/Cargo.toml:7"),
        "{stdout}{stderr}"
    );
    assert!(!stdout.contains("web/"), "{stdout}");
    assert!(!stdout.contains("api/"), "{stdout}");
}

#[test]
fn a_manifest_at_the_root_turns_discovery_off() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), NESTED);
    write(
        dir.path(),
        &[
            (
                "Cargo.toml",
                "[package]\nname = \"top\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
            ),
            ("src/main.rs", "fn main() {}\n"),
        ],
    );
    let (stdout, stderr, code) = deadcode(dir.path(), &[]);
    assert_eq!(code, Some(0), "{stdout}{stderr}");
    assert!(!stdout.contains("web/"), "{stdout}");
    assert!(!stdout.contains("tools/cli"), "{stdout}");
}

#[test]
fn loose_python_files_are_analyzed_when_no_project_is_found() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        &[
            ("scripts/report.py", "def stale():\n    return 1\n"),
            ("env/lib/site.py", "def vendored():\n    return 1\n"),
        ],
    );
    std::fs::write(dir.path().join("env/pyvenv.cfg"), "home = /usr\n").unwrap();
    let (stdout, stderr, code) = deadcode(dir.path(), &[]);
    assert_eq!(code, Some(1), "{stdout}{stderr}");
    assert!(
        stdout.contains("scripts/report.py:1: unused function 'stale'"),
        "{stdout}"
    );
    assert!(!stdout.contains("vendored"), "{stdout}");
}

#[test]
fn nothing_to_analyze_names_what_was_looked_for() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), &[("docs/README.md", "# docs\n")]);
    let (stdout, stderr, code) = deadcode(dir.path(), &[]);
    assert_eq!(code, Some(0), "{stdout}{stderr}");
    assert!(
        stderr.contains("found no package.json, pyproject.toml, setup.py, setup.cfg, requirements*.txt, Cargo.toml or Python file in "),
        "{stderr}"
    );
    assert!(
        stderr.contains("or its subfolders, nothing to analyze"),
        "{stderr}"
    );
}

const MIXED: &[(&str, &str)] = &[
    (
        "package.json",
        "{\"name\":\"demo\",\"private\":true,\"main\":\"src/index.ts\"}\n",
    ),
    (
        "src/index.ts",
        "import { used } from './lib';\nimport { b } from './odd,name';\nconsole.log(used, b);\n",
    ),
    (
        "src/lib.ts",
        "export const used = 1;\nexport const unused = 2;\n",
    ),
    (
        "src/odd,name.ts",
        "export const b = 1;\nexport const spare = 2;\n",
    ),
    (
        "pyproject.toml",
        "[project]\nname = \"demo\"\nversion = \"0.1.0\"\n",
    ),
    (
        "app.py",
        "import os\n\ndef used():\n    return 1\n\ndef unused_func():\n    return 2\n\nprint(used())\n",
    ),
];

#[test]
fn markdown_reporter_writes_one_table_per_section() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), MIXED);
    let (stdout, stderr, code) = deadcode(dir.path(), &["--reporter", "markdown"]);
    assert_eq!(code, Some(1), "{stdout}{stderr}");
    assert!(stdout.starts_with("# Dead code report\n"), "{stdout}");
    assert!(stdout.contains("## Unused exports (2)"), "{stdout}");
    assert!(
        stdout.contains("| unused | src/lib.ts:2:14 | error |"),
        "{stdout}"
    );
    assert!(stdout.contains("## python (2)"), "{stdout}");
    assert!(
        stdout.contains("| unused_func | function | app.py:6 | 60% |"),
        "{stdout}"
    );
    assert!(
        stdout.contains("| os | import | app.py:1 | 90% |"),
        "{stdout}"
    );
}

#[test]
fn codeclimate_reporter_writes_unique_fingerprinted_issues() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), MIXED);
    let (stdout, stderr, code) = deadcode(dir.path(), &["--reporter", "codeclimate"]);
    assert_eq!(code, Some(1), "{stdout}{stderr}");
    let issues: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    let issues = issues.as_array().unwrap();
    assert_eq!(issues.len(), 4, "{stdout}");
    let mut fingerprints: Vec<&str> = issues
        .iter()
        .map(|issue| issue["fingerprint"].as_str().unwrap())
        .collect();
    fingerprints.sort_unstable();
    fingerprints.dedup();
    assert_eq!(fingerprints.len(), 4, "{stdout}");
    let function = issues
        .iter()
        .find(|issue| issue["check_name"] == "V103")
        .unwrap_or_else(|| panic!("{stdout}"));
    assert_eq!(function["description"], "unused function 'unused_func'");
    assert_eq!(function["location"]["path"], "app.py");
    assert_eq!(function["location"]["lines"]["begin"], 6);
    assert_eq!(function["location"]["lines"]["end"], 7);
    assert_eq!(function["severity"], "major");
    let (again, _, _) = deadcode(dir.path(), &["--reporter", "codeclimate"]);
    assert_eq!(stdout, again, "fingerprints are stable across runs");
}

#[test]
fn github_actions_reporter_escapes_annotation_properties() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), MIXED);
    let (stdout, stderr, code) = deadcode(dir.path(), &["--reporter", "github-actions"]);
    assert_eq!(code, Some(1), "{stdout}{stderr}");
    let lines: Vec<&str> = stdout.lines().collect();
    for expected in [
        "::error file=src/lib.ts,line=2,col=14,title=Unused exports::unused",
        "::error file=src/odd%2Cname.ts,line=2,col=14,title=Unused exports::spare",
        "::error file=app.py,line=1,endLine=1,title=V104::unused import 'os'",
        "::error file=app.py,line=6,endLine=7,title=V103::unused function 'unused_func'",
    ] {
        assert!(lines.contains(&expected), "{expected}\n{stdout}");
    }
}

#[test]
fn whitelist_reporter_and_make_whitelist_print_vulture_whitelists() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        &MIXED
            .iter()
            .copied()
            .filter(|(path, _)| matches!(*path, "app.py" | "pyproject.toml"))
            .collect::<Vec<_>>(),
    );
    let expected = "os  # unused import (app.py:1)\nunused_func  # unused function (app.py:6)\n";
    for args in [&["--reporter", "whitelist"][..], &["--make-whitelist"][..]] {
        let (stdout, stderr, code) = deadcode(dir.path(), args);
        assert_eq!(code, Some(1), "{args:?}: {stdout}{stderr}");
        assert_eq!(stdout, expected, "{args:?}");
    }
    std::fs::write(dir.path().join("whitelist.py"), expected).unwrap();
    let (stdout, stderr, code) = deadcode(dir.path(), &[]);
    assert_eq!(code, Some(0), "{stdout}{stderr}");
}

#[test]
fn python_names_used_in_a_file_with_another_encoding_are_used() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        &[
            (
                "a.py",
                "def helper(x):\n    return x\n\n\ndef other(x):\n    return x\n",
            ),
            ("bad.py", "from a import other\nprint \"x\"\nother(1)\n"),
        ],
    );
    std::fs::write(
        dir.path().join("latin.py"),
        b"# -*- coding: latin-1 -*-\nfrom a import helper\nX = \"\xe9\"\nhelper(X)\n",
    )
    .unwrap();
    let (stdout, stderr, code) = deadcode(dir.path(), &["--lang", "python"]);
    assert_eq!(stdout, "a.py:5: unused function 'other' (60% confidence)\n");
    assert!(stderr.contains("skipped bad.py: "), "{stderr}");
    assert_eq!(code, Some(1));
}
