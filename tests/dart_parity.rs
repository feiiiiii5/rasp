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

const FIXABLE: &[(&str, &str)] = &[
    (
        "app/pubspec.yaml",
        "name: demo\nenvironment:\n  sdk: ^3.0.0\n",
    ),
    (
        "app/analysis_options.yaml",
        "analyzer:\n  exclude: [gen/**]\nlinter:\n  rules: [depend_on_referenced_packages, prefer_single_quotes, prefer_final_locals, prefer_const_constructors, unnecessary_new, unnecessary_this]\n",
    ),
    (
        "app/lib/a.dart",
        "import \"package:path/path.dart\" as p;\nimport 'dart:io';\nclass A {\n  const A();\n  int x() {\n    var s = \"é😀 a\";\n    print(s);\n    print(\"b\");\n    return this.y();\n  }\n\n  int y() => 1;\n}\n\nA f() {\n  var a = new A();\n  print(p.join(\"a\", \"b\"));\n  return a;\n}\n",
    ),
    (
        "app/lib/b.dart",
        "void g() {\r\n  print(\"a\");\r\n  var x = 1;\r\n  print(x);\r\n}\r\n",
    ),
    ("app/lib/bom.dart", "\u{feff}final String a = \"a\";\n"),
    ("app/lib/same.dart", "void h() {}\n"),
    ("app/gen/c.dart", "void c() {\n  print(\"a\");\n}\n"),
    (
        "path/pubspec.yaml",
        "name: path\nenvironment:\n  sdk: ^3.0.0\n",
    ),
    (
        "path/lib/path.dart",
        "String join(String a, String b) => a + b;\n",
    ),
    (
        "app/.dart_tool/package_config.json",
        r#"{"configVersion":2,"packages":[{"name":"path","rootUri":"../../path","packageUri":"lib/","languageVersion":"3.0"},{"name":"demo","rootUri":"../","packageUri":"lib/","languageVersion":"3.0"}]}"#,
    ),
];

#[test]
fn lint_fix_matches_dart_fix_with_a_dependency_and_an_excluded_file() {
    let Some(dart) = official() else {
        return;
    };
    let write = |files: &[(&str, &str)]| {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        for (rel, text) in files {
            let path = root.join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        (dir, root)
    };
    let read = |root: &Path| -> Vec<(&str, String)> {
        FIXABLE
            .iter()
            .map(|(rel, _)| (*rel, std::fs::read_to_string(root.join(rel)).unwrap()))
            .collect()
    };
    let (_dir, root) = write(FIXABLE);
    let (_expected_dir, expected) = write(FIXABLE);
    let output = Command::new(&dart)
        .args(["fix", "--apply"])
        .current_dir(expected.join("app"))
        .output()
        .unwrap();
    assert!(output.status.success(), "dart fix failed");
    let output = rasp(&root.join("app"), &dart, &["lint", "--fix", "."]);
    let said = String::from_utf8_lossy(&output.stdout);
    let (got, mut expected) = (read(&root), read(&expected));
    for (rel, text) in &mut expected {
        if *rel == "app/pubspec.yaml" {
            FIXABLE[0].1.clone_into(text);
        }
        if *rel == "app/lib/bom.dart" && !text.starts_with('\u{feff}') {
            text.insert(0, '\u{feff}');
        }
    }
    assert_eq!(got, expected, "{said}");
    for (before, after) in FIXABLE.iter().zip(&got).take(5).skip(2) {
        assert_ne!(before.1, after.1, "{} has something to fix", before.0);
    }

    let (_dir, root) = write(FIXABLE);
    drop(rasp(&root, &dart, &["lint", "--fix", "app/lib/b.dart"]));
    for ((rel, before), now) in FIXABLE.iter().zip(read(&root)) {
        assert_eq!(now.1 == *before, *rel != "app/lib/b.dart", "{rel}");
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

fn demo(files: &[(&str, &str)]) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    for (rel, text) in files {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    (dir, root)
}

const PUBSPEC: &str = "name: demo\nenvironment:\n  sdk: ^3.10.0\n";

#[test]
fn lint_fix_leaves_the_pubspec_alone() {
    let Some(dart) = official() else {
        return;
    };
    let (_dir, root) = demo(&[
        ("pubspec.yaml", PUBSPEC),
        (
            "analysis_options.yaml",
            "linter:\n  rules:\n    - depend_on_referenced_packages\n    - unnecessary_new\n",
        ),
        (
            ".dart_tool/package_config.json",
            r#"{"configVersion":2,"packages":[{"name":"other","rootUri":"../other","packageUri":"lib/","languageVersion":"3.10"},{"name":"demo","rootUri":"../","packageUri":"lib/","languageVersion":"3.10"}]}"#,
        ),
        (
            "other/pubspec.yaml",
            "name: other\nenvironment:\n  sdk: ^3.10.0\n",
        ),
        ("other/lib/other.dart", "int other = 1;\n"),
        (
            "lib/main.dart",
            "import 'package:other/other.dart';\n\nObject made() => new Object();\nvoid main() => print(other);\n",
        ),
    ]);
    drop(rasp(&root, &dart, &["lint", "--fix", "."]));
    let read = |rel: &str| std::fs::read_to_string(root.join(rel)).unwrap();
    assert_eq!(read("pubspec.yaml"), PUBSPEC);
    assert!(!read("lib/main.dart").contains("new "));
}

#[test]
fn lint_fix_keeps_a_part_and_its_library_together() {
    let Some(dart) = official() else {
        return;
    };
    let part = "part of 'library.dart';\n\nvoid f() {\n  var x = make();\n  print(x);\n}\n";
    let old = "Object made() => new Object();\n";
    for own_fix in ["", "\nObject made() => new Object();\n"] {
        let library = format!("import 'b.dart';\n\npart 'part.dart';\n{own_fix}");
        let files = [
            ("pubspec.yaml", PUBSPEC),
            (
                "analysis_options.yaml",
                "linter:\n  rules:\n    - always_specify_types\n    - unnecessary_new\n",
            ),
            ("lib/library.dart", &library),
            ("lib/part.dart", part),
            ("lib/b.dart", "import 'c.dart';\n\nC make() => C();\n"),
            ("lib/c.dart", "class C {}\n"),
            ("lib/old.dart", old),
        ];
        for asked in ["lib/part.dart", "lib/library.dart"] {
            let (_dir, root) = demo(&files);
            let read = |rel: &str| std::fs::read_to_string(root.join(rel)).unwrap();
            let output = rasp(&root, &dart, &["lint", "--fix", asked, "lib/old.dart"]);
            let said = String::from_utf8_lossy(&output.stderr);
            assert!(said.contains(&format!("{asked} was not fixed")), "{said}");
            let other = if asked == "lib/part.dart" {
                ("lib/library.dart", library.as_str())
            } else {
                ("lib/part.dart", part)
            };
            assert_eq!(read(other.0), other.1);
            assert!(!read("lib/library.dart").contains("c.dart"));
            assert!(read("lib/part.dart").contains("var x"));
            assert_ne!(read("lib/old.dart"), old);
        }
        let (_dir, root) = demo(&files);
        let read = |rel: &str| std::fs::read_to_string(root.join(rel)).unwrap();
        drop(rasp(&root, &dart, &["lint", "--fix", "."]));
        assert!(read("lib/library.dart").contains("import 'c.dart';"));
        assert!(read("lib/part.dart").contains("C x = make()"));
    }
}

#[test]
fn lint_fix_asks_for_the_packages_that_a_fix_depends_on() {
    let Some(dart) = official() else {
        return;
    };
    let source = "import 'package:flutter/material.dart';\n\nfinal Color? shade = Colors.red;\nObject made() => new Object();\n";
    let options = "linter:\n  rules:\n    - unnecessary_new\n";
    for (dependency, wanted) in [
        ("flutter:\n    sdk: flutter", "flutter pub get"),
        ("path: any", "dart pub get"),
    ] {
        let pubspec = format!("{PUBSPEC}dependencies:\n  {dependency}\n");
        let (_dir, root) = demo(&[
            ("app/pubspec.yaml", &pubspec),
            ("app/analysis_options.yaml", options),
            ("app/lib/main.dart", source),
            ("tool/pubspec.yaml", PUBSPEC),
            ("tool/analysis_options.yaml", options),
            ("tool/lib/tool.dart", "Object made() => new Object();\n"),
        ]);
        let output = rasp(&root, &dart, &["lint", "--fix", "."]);
        let said = String::from_utf8_lossy(&output.stderr);
        assert!(
            said.contains(&format!("run `{wanted}` first in app")),
            "{said}"
        );
        let read = |rel: &str| std::fs::read_to_string(root.join(rel)).unwrap();
        assert_eq!(read("app/lib/main.dart"), source);
        assert_eq!(read("tool/lib/tool.dart"), "Object made() => Object();\n");
    }
}

#[test]
fn lint_fix_names_every_package_that_is_not_ready() {
    let Some(dart) = official() else {
        return;
    };
    let source = "Object made() => new Object();\n";
    let config = r#"{"configVersion":2,"packages":[{"name":"demo","rootUri":"../","packageUri":"lib/"},{"name":"member","rootUri":"../member/","packageUri":"lib/"}]}"#;
    let named = |name: &str, dependency: &str| {
        let pubspec = PUBSPEC.replace("demo", name);
        format!("{pubspec}dependencies:\n  {dependency}\n")
    };
    let (_dir, root) = demo(&[
        (
            "analysis_options.yaml",
            "linter:\n  rules:\n    - unnecessary_new\n",
        ),
        ("pubspec.yaml", &named("demo", "path: any")),
        (".dart_tool/package_config.json", config),
        ("lib/main.dart", source),
        ("member/pubspec.yaml", &named("member", "path: any")),
        ("member/lib/main.dart", source),
        ("example/pubspec.yaml", &named("example", "path: any")),
        ("example/lib/main.dart", source),
        (
            "app/pubspec.yaml",
            &named("app", "flutter:\n    sdk: flutter"),
        ),
        ("app/lib/main.dart", source),
    ]);
    let output = rasp(&root, &dart, &["lint", "--fix", "."]);
    let said = String::from_utf8_lossy(&output.stderr);
    for wanted in [
        "run `dart pub get` first in example:",
        "run `flutter pub get` first in app:",
    ] {
        assert!(said.contains(wanted), "{said}");
    }
    let shown = String::from_utf8_lossy(&output.stdout);
    assert!(!shown.contains("could not run"), "{shown}");
    let read = |rel: &str| std::fs::read_to_string(root.join(rel)).unwrap();
    for ready in ["lib/main.dart", "member/lib/main.dart"] {
        assert_eq!(read(ready), "Object made() => Object();\n", "{ready}");
    }
    for unready in ["example/lib/main.dart", "app/lib/main.dart"] {
        assert_eq!(read(unready), source, "{unready}");
    }
}

#[test]
fn lint_fix_leaves_text_that_is_not_utf8_alone_and_fixes_the_rest() {
    let Some(dart) = official() else {
        return;
    };
    let (_dir, root) = demo(&[
        ("pubspec.yaml", PUBSPEC),
        (
            "analysis_options.yaml",
            "linter:\n  rules:\n    - unnecessary_new\n",
        ),
        (
            "lib/wide \u{e9}.dart",
            "// \u{1f600}\u{1f468}\u{200d}\u{1f469}\r\nObject a = new Object();\r\nObject b = new Object();",
        ),
    ]);
    let broken = b"Object made() => new Object(); // \xff\xfe\n";
    std::fs::write(root.join("lib/latin.dart"), broken).unwrap();
    drop(rasp(&root, &dart, &["lint", "--fix", "."]));
    assert_eq!(std::fs::read(root.join("lib/latin.dart")).unwrap(), broken);
    assert_eq!(
        std::fs::read_to_string(root.join("lib/wide \u{e9}.dart")).unwrap(),
        "// \u{1f600}\u{1f468}\u{200d}\u{1f469}\r\nObject a = Object();\r\nObject b = Object();"
    );
}

#[cfg(unix)]
#[test]
fn a_dart_server_that_dies_or_hangs_changes_nothing() {
    use std::os::unix::fs::PermissionsExt as _;

    let source = "Object made() => new Object();\n";
    for (server, reason) in [
        ("exit 3", "ended before it answered"),
        ("sleep 60 & exit 3", "ended before it answered"),
        (
            "setsid sleep 60 > /dev/null & exit 3",
            "ended before it answered",
        ),
        (
            "read -r line; echo '{\"id\":\"1\"}'; echo oops >&2; exit 0",
            "oops",
        ),
        (
            "read -r line; echo 'not json'; sleep 60",
            "timed out after 4s",
        ),
        (
            "read -r line; echo '{\"id\":\"1\",\"error\":{\"message\":\"no such request\"}}'; sleep 60",
            "no such request",
        ),
    ] {
        let (_dir, root) = demo(&[
            ("pubspec.yaml", PUBSPEC),
            ("lib/main.dart", source),
            ("rasp.toml", "[limits]\ntimeout = 4\n"),
        ]);
        let outside = tempfile::tempdir().unwrap();
        let dart = outside.path().join("dart");
        std::fs::write(
            &dart,
            format!("#!/bin/sh\n[ \"$1\" = language-server ] || exit 0\n{server}\n"),
        )
        .unwrap();
        std::fs::set_permissions(&dart, std::fs::Permissions::from_mode(0o755)).unwrap();
        let started = std::time::Instant::now();
        let output = rasp(&root, &dart, &["lint", "--fix", "."]);
        assert!(started.elapsed().as_secs() < 30, "{server}");
        let said = String::from_utf8_lossy(&output.stderr);
        assert!(
            said.contains("could not fix its files") && said.contains(reason),
            "{server}: {said}"
        );
        assert_eq!(
            std::fs::read_to_string(root.join("lib/main.dart")).unwrap(),
            source
        );
    }
}

#[cfg(unix)]
#[test]
fn a_dart_server_that_hangs_is_not_asked_again_for_every_package() {
    use std::os::unix::fs::PermissionsExt as _;

    let source = "Object made() => new Object();\n";
    let packages: Vec<(String, String)> = (0..8)
        .map(|n| (format!("p{n}/pubspec.yaml"), format!("p{n}/lib/a.dart")))
        .collect();
    let mut files = vec![("rasp.toml", "[limits]\ntimeout = 1\n")];
    for (pubspec, lib) in &packages {
        files.extend([(pubspec.as_str(), PUBSPEC), (lib.as_str(), source)]);
    }
    let (_dir, root) = demo(&files);
    let outside = tempfile::tempdir().unwrap();
    let dart = outside.path().join("dart");
    let asked = outside.path().join("asked");
    let script = format!(
        "#!/bin/sh\n[ \"$1\" = language-server ] || exit 0\necho >> {}\nsleep 60\n",
        asked.display()
    );
    std::fs::write(&dart, script).unwrap();
    std::fs::set_permissions(&dart, std::fs::Permissions::from_mode(0o755)).unwrap();
    let output = rasp(&root, &dart, &["lint", "--fix", "."]);
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(
        said.contains("dart fix failed in p0 and 7 more packages: dart timed out"),
        "{said}"
    );
    assert_eq!(std::fs::read_to_string(asked).unwrap(), "\n");
}
