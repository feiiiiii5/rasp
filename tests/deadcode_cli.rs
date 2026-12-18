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
