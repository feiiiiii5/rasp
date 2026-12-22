use std::collections::BTreeSet;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn official() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("RASP_PARITY_DART") {
        return Some(PathBuf::from(path));
    }
    assert!(
        std::env::var_os("CI").is_none(),
        "RASP_PARITY_DART must point at the official dart binary in CI"
    );
    None
}

const FILES: &[(&str, &str)] = &[
    ("pubspec.yaml", "name: demo\nenvironment:\n  sdk: ^3.10.0\n"),
    (
        "analysis_options.yaml",
        "linter:\n  rules:\n    - prefer_single_quotes\n    - unnecessary_new\nformatter:\n  page_width: 60\n",
    ),
    (
        "lib/main.dart",
        "import \"dart:io\";\nvoid main( ){\nvar names=new List<String>.empty(growable: true);names.add(\"a\");\nint count = \"x\";\nprint( names );}\n",
    ),
    (
        "lib/src/model.dart",
        "class Model{final String name;Model(this.name);String greet()=>\"hello, \"+name+\" and welcome to the demo app\";}\n",
    ),
];

type Key = (String, u64, u64, String);

fn project() -> (tempfile::TempDir, PathBuf) {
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
    (dir, root)
}

fn rasp(root: &Path, dart: &Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(args)
        .current_dir(root)
        .env("RASP_DART", dart)
        .env_remove("GITHUB_ACTIONS")
        .output()
        .unwrap()
}

fn dart_format(dart: &Path, root: &Path, rel: &str, text: &str) -> String {
    let mut child = Command::new(dart)
        .args(["format", "--output=show", &format!("--stdin-name={rel}")])
        .current_dir(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(text.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success(), "dart format failed on {rel}");
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn a_syntax_error_is_the_first_reason_fmt_gives() {
    let Some(dart) = official() else {
        return;
    };
    let (_dir, root) = project();
    std::fs::write(root.join("lib/broken.dart"), "void main( {\n").unwrap();
    std::fs::write(
        root.join("analysis_options.yaml"),
        "include: package:lints/core.yaml\n",
    )
    .unwrap();
    let output = rasp(&root, &dart, &["fmt", "lib/broken.dart"]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let first = stdout.lines().next().unwrap();
    assert!(first.contains("Could not format"), "{stdout}");
}

#[test]
fn fmt_matches_dart_format() {
    let Some(dart) = official() else {
        return;
    };
    let (_dir, root) = project();
    let output = rasp(&root, &dart, &["fmt", "."]);
    assert!(
        output.status.success(),
        "rasp fmt failed: {}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let (_expected_dir, expected) = project();
    for (rel, original) in FILES.iter().filter(|(rel, _)| rel.starts_with("lib/")) {
        let got = std::fs::read_to_string(root.join(rel)).unwrap();
        assert_ne!(got, *original, "{rel} was reformatted");
        assert_eq!(
            got,
            dart_format(&dart, &expected, rel, original),
            "{rel} differs from dart format"
        );
    }
}

const STUB: &str = "Future<void>  wait() async {\n  List<String> aLongVariableName =\n      await anotherLongObjectName.aLongMethodNameHere();\n}\n";

const OLD: &[(&str, &str)] = &[
    (
        "pubspec.yaml",
        "name: demo\nenvironment:\n  sdk: \">=3.0.0 <4.0.0\"\n",
    ),
    (
        "lib/main.dart",
        "void main( ) {\n  final result = someFunction(argumentNumberOne, argumentNumberTwo,\n      argumentNumberThree, argumentNumberFour);\n}\n",
    ),
    (
        "lib/model.dart",
        "class Model {\n  const Model({required final String name, this.other})  : _name = name;\n  final String _name;\n  final int? other;\n}\n",
    ),
    ("lib/stub/pubspec.yaml", "name: stub\n"),
    ("lib/stub/demo.dart", STUB),
];

#[test]
fn fmt_uses_the_language_version_of_the_pubspec_before_pub_get() {
    let Some(dart) = official() else {
        return;
    };
    let project = |resolved: bool| {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        std::fs::create_dir_all(root.join("lib/stub")).unwrap();
        for (rel, text) in OLD {
            std::fs::write(root.join(rel), text).unwrap();
        }
        if resolved {
            std::fs::create_dir_all(root.join(".dart_tool")).unwrap();
            std::fs::write(
                root.join(".dart_tool/package_config.json"),
                "{\"configVersion\":2,\"packages\":[{\"name\":\"demo\",\"rootUri\":\"../\",\"packageUri\":\"lib/\",\"languageVersion\":\"3.0\"}]}",
            )
            .unwrap();
        }
        (dir, root)
    };
    let (_dir, fresh) = project(false);
    let output = rasp(&fresh, &dart, &["fmt", "lib"]);
    assert!(
        output.status.success(),
        "rasp fmt failed: {}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let (_resolved_dir, resolved) = project(true);
    for (rel, original) in OLD.iter().filter(|(rel, _)| !rel.ends_with("yaml")) {
        let got = std::fs::read_to_string(fresh.join(rel)).unwrap();
        assert_ne!(got, *original, "{rel} was reformatted");
        assert_eq!(
            got,
            dart_format(&dart, &resolved, rel, original),
            "{rel} differs from dart format after dart pub get"
        );
    }
}

fn analyze_findings(dart: &Path, root: &Path) -> BTreeSet<Key> {
    let output = Command::new(dart)
        .args(["analyze", "--format=machine"])
        .current_dir(root)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&output.stderr).into_owned()
        + &String::from_utf8_lossy(&output.stdout);
    let prefix = root
        .to_string_lossy()
        .trim_start_matches(r"\\?\")
        .to_owned();
    text.lines()
        .filter_map(|line| {
            let mut fields = vec![String::new()];
            let mut chars = line.chars();
            while let Some(c) = chars.next() {
                match c {
                    '\\' => fields.last_mut().unwrap().extend(chars.next()),
                    '|' => fields.push(String::new()),
                    _ => fields.last_mut().unwrap().push(c),
                }
            }
            let [_, _, code, file, line, column, _, _] = &fields[..] else {
                return None;
            };
            let rel = file
                .strip_prefix(&prefix)
                .unwrap_or(file)
                .trim_start_matches(['/', '\\'])
                .replace('\\', "/");
            Some((
                rel,
                line.parse().ok()?,
                column.parse().ok()?,
                format!("dart/{}", code.to_ascii_lowercase()),
            ))
        })
        .collect()
}

#[cfg(unix)]
#[test]
fn lint_says_when_dart_analyze_fails() {
    use std::os::unix::fs::PermissionsExt as _;

    let (_dir, root) = project();
    let outside = tempfile::tempdir().unwrap();
    let dart = outside.path().join("dart");
    std::fs::write(
        &dart,
        "#!/bin/sh\n[ \"$1\" = analyze ] || exit 0\necho 'the analysis server crashed' >&2\nexit 255\n",
    )
    .unwrap();
    std::fs::set_permissions(&dart, std::fs::Permissions::from_mode(0o755)).unwrap();
    let output = rasp(&root, &dart, &["lint", "."]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stdout.contains("incomplete") && stderr.contains("the analysis server crashed"),
        "files dart never analyzed are not reported as clean: {stdout}{stderr}"
    );
}

fn rasp_findings(root: &Path, dart: &Path) -> BTreeSet<Key> {
    let output = rasp(root, dart, &["lint", "--output-format", "json", "."]);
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
fn lint_matches_dart_analyze() {
    let Some(dart) = official() else {
        return;
    };
    let (_dir, root) = project();
    let want = analyze_findings(&dart, &root);
    assert!(
        want.iter().any(|k| k.3 == "dart/prefer_single_quotes"),
        "analysis_options applies: {want:?}"
    );
    assert!(
        want.iter().any(|k| k.3 == "dart/invalid_assignment"),
        "errors are reported: {want:?}"
    );
    assert_eq!(rasp_findings(&root, &dart), want);
}

#[test]
fn lint_fix_matches_dart_fix() {
    let Some(dart) = official() else {
        return;
    };
    let (_expected_dir, expected) = project();
    let status = Command::new(&dart)
        .args(["fix", "--apply"])
        .current_dir(&expected)
        .status()
        .unwrap();
    assert!(status.success(), "dart fix failed");
    let (_dir, root) = project();
    drop(rasp(&root, &dart, &["lint", "--fix", "."]));
    let mut changed = 0;
    for (rel, original) in FILES {
        let got = std::fs::read_to_string(root.join(rel)).unwrap();
        changed += usize::from(got != *original);
        assert_eq!(
            got,
            std::fs::read_to_string(expected.join(rel)).unwrap(),
            "{rel} differs from dart fix --apply"
        );
    }
    assert!(changed > 0, "dart fix changed something");
}

const NESTED: &[(&str, &str)] = &[
    ("pubspec.yaml", "name: demo\nenvironment:\n  sdk: ^3.10.0\n"),
    ("lib/main.dart", "void main() {\n  int count = 1;\n}\n"),
    (
        "example/pubspec.yaml",
        "name: example\nenvironment:\n  sdk: ^3.10.0\n",
    ),
    (
        "example/lib/main.dart",
        "void main() {\n  int count = 1;\n}\n",
    ),
    (
        "plugins/camera/pubspec.yaml",
        "name: camera\nenvironment:\n  sdk: ^3.10.0\n",
    ),
    (
        "plugins/camera/lib/main.dart",
        "void main() {\n  int count = 1;\n}\n",
    ),
];

fn unused_variables(dart: &Path, files: &[(&str, &str)]) -> Vec<String> {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    for (rel, text) in files {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let output = rasp(&root, dart, &["lint", "--output-format", "json", "."]);
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    value["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| {
            assert_eq!(d["rule"], "dart/unused_local_variable");
            d["path"].as_str().unwrap().to_owned()
        })
        .collect()
}

#[test]
fn lint_reports_a_nested_package_once() {
    let Some(dart) = official() else {
        return;
    };
    assert_eq!(
        unused_variables(&dart, NESTED),
        [
            "example/lib/main.dart",
            "lib/main.dart",
            "plugins/camera/lib/main.dart",
        ]
    );
}

#[test]
fn lint_checks_files_outside_a_package() {
    let Some(dart) = official() else {
        return;
    };
    let unused = "void main() {\n  int count = 1;\n}\n";
    assert_eq!(
        unused_variables(
            &dart,
            &[
                ("tips/map + set/main.dart", unused),
                (
                    "app/pubspec.yaml",
                    "name: app\nenvironment:\n  sdk: ^3.10.0\n"
                ),
                ("app/lib/main.dart", unused),
            ],
        ),
        ["app/lib/main.dart", "tips/map + set/main.dart"]
    );
}

const EXCLUDED: &[(&str, &str)] = &[
    ("pubspec.yaml", "name: app\nenvironment:\n  sdk: ^3.10.0\n"),
    (
        "analysis_options.yaml",
        "analyzer:\n  exclude:\n    - vendored/**\n    - \"**/*.g.dart\"\nlinter:\n  rules:\n    - unnecessary_new\n",
    ),
    ("lib/main.dart", "Object made() => new Object();\n"),
    ("lib/model.g.dart", "Object made() => new Object();\n"),
    (
        "vendored/camera/pubspec.yaml",
        "name: camera\nenvironment:\n  sdk: ^3.10.0\n",
    ),
    (
        "vendored/camera/analysis_options.yaml",
        "linter:\n  rules:\n    - unnecessary_new\n",
    ),
    (
        "vendored/camera/lib/main.dart",
        "Object made() => new Object();\n",
    ),
    (
        "example/pubspec.yaml",
        "name: example\nenvironment:\n  sdk: ^3.10.0\n",
    ),
    (
        "example/analysis_options.yaml",
        "linter:\n  rules:\n    - unnecessary_new\n",
    ),
    ("example/lib/main.dart", "Object made() => new Object();\n"),
    (
        "example/lib/model.g.dart",
        "Object made() => new Object();\n",
    ),
];

#[test]
fn an_outer_exclude_applies_to_nested_packages() {
    let Some(dart) = official() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    for (rel, text) in EXCLUDED {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let want = analyze_findings(&dart, &root);
    assert!(
        want.iter()
            .map(|key| key.0.as_str())
            .eq(["example/lib/main.dart", "lib/main.dart"]),
        "{want:?}"
    );
    assert_eq!(rasp_findings(&root, &dart), want);
    drop(rasp(&root, &dart, &["lint", "--fix", "."]));
    for (rel, text) in EXCLUDED {
        let changed = std::fs::read_to_string(root.join(rel)).unwrap() != *text;
        assert_eq!(changed, want.iter().any(|key| key.0 == *rel), "{rel}");
    }
}

#[cfg(unix)]
#[test]
fn packages_that_share_analyzer_plugins_are_analyzed_together() {
    use std::os::unix::fs::PermissionsExt as _;

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let shared = root.join("shared");
    for (rel, text) in [
        (
            "shared/analysis_options.yaml",
            "plugins:\n  house_lints:\n    path: house_lints\n",
        ),
        ("shared/one/pubspec.yaml", "name: one\n"),
        ("shared/one/lib/one.dart", "void one() {}\n"),
        ("shared/two/pubspec.yaml", "name: two\n"),
        ("shared/two/lib/two.dart", "void two() {}\n"),
        ("alone/pubspec.yaml", "name: alone\n"),
        ("alone/lib/alone.dart", "void alone() {}\n"),
    ] {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let tools = tempfile::tempdir().unwrap();
    let dart = tools.path().join("dart");
    let log = tools.path().join("log");
    std::fs::write(
        &dart,
        format!("#!/bin/sh\necho \"$@\" >> '{}'\n", log.display()),
    )
    .unwrap();
    std::fs::set_permissions(&dart, std::fs::Permissions::from_mode(0o755)).unwrap();
    drop(rasp(&root, &dart, &["lint", "--no-cache", "."]));
    let runs = std::fs::read_to_string(&log).unwrap();
    assert_eq!(
        runs.lines()
            .filter(|line| line.starts_with("analyze"))
            .collect::<Vec<_>>(),
        [format!(
            "analyze --format=machine {} {}",
            root.join("alone").display(),
            shared.display()
        )]
    );
}
