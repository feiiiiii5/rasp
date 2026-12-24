use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

type Key = (String, u64, u64, String);

const DEFAULT_CHECKS: &str = "clang-diagnostic-*,bugprone-*,-bugprone-easily-swappable-parameters";
const ANALYZER_CHECKS: &str = "clang-diagnostic-*,clang-analyzer-*,bugprone-*";

fn official() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("RASP_PARITY_CLANG_TIDY") {
        return Some(PathBuf::from(path));
    }
    assert!(
        std::env::var_os("CI").is_none(),
        "RASP_PARITY_CLANG_TIDY must point at the official clang-tidy binary in CI"
    );
    None
}

const FILES: &[(&str, &str)] = &[
    (
        "src/null.c",
        "#include <stddef.h>\n\nint first(int *p) {\n  if (p == NULL) {\n    return *p;\n  }\n  return 0;\n}\n\nint pick(int a) {\n  if (a) {\n    return 1;\n  } else {\n    return 1;\n  }\n}\n\nint missing(int a) {\n  if (a) {\n    return 1;\n  }\n}\n",
    ),
    (
        "src/flag.c",
        "#ifdef FEATURE\nint garbage(void) {\n  int x;\n  return x;\n}\n\nint partial(int a) {\n  if (a) {\n    return 1;\n  }\n}\n#endif\nint keep(void) { return 1; }\n",
    ),
    (
        "src/copy.cpp",
        "#include <cstring>\n\nvoid copy(char *dst, const char *src) {\n  char buf[4];\n  std::strcpy(buf, src);\n  int n = sizeof(buf) / sizeof(char *);\n  (void)n;\n  dst[0] = buf[0];\n}\n",
    ),
];

fn project(database: bool) -> (tempfile::TempDir, PathBuf) {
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
    if database {
        let entries: Vec<serde_json::Value> = FILES
            .iter()
            .map(|(rel, _)| {
                let compiler = if Path::new(rel)
                    .extension()
                    .is_some_and(|extension| extension.eq_ignore_ascii_case("cpp"))
                {
                    "clang++"
                } else {
                    "clang"
                };
                serde_json::json!({
                    "directory": root.to_string_lossy(),
                    "file": rel,
                    "arguments": [compiler, "-DFEATURE", "-c", rel],
                })
            })
            .collect();
        std::fs::create_dir_all(root.join("build")).unwrap();
        std::fs::write(
            root.join("build/compile_commands.json"),
            serde_json::to_string(&entries).unwrap(),
        )
        .unwrap();
    }
    (dir, root)
}

fn tidy_findings(tidy: &Path, root: &Path, database: bool, checks: &str) -> BTreeSet<Key> {
    let mut command = Command::new(tidy);
    _ = command.args(["--quiet", &format!("--checks={checks}")]);
    if database {
        _ = command.arg("-p").arg(root.join("build"));
    }
    _ = command.args(FILES.iter().map(|(rel, _)| *rel));
    if !database {
        _ = command.arg("--");
        if cfg!(target_os = "macos") {
            let sdk = Command::new("xcrun")
                .arg("--show-sdk-path")
                .output()
                .unwrap();
            _ = command
                .arg("-isysroot")
                .arg(String::from_utf8_lossy(&sdk.stdout).trim());
        }
    }
    let output = command.current_dir(root).output().unwrap();
    parse_tidy(root, &output.stdout)
}

fn parse_tidy(root: &Path, stdout: &[u8]) -> BTreeSet<Key> {
    let pattern =
        regex::Regex::new(r"^(.+?):(\d+):(\d+): (?:warning|error): .* \[([^\]]+)\]$").unwrap();
    String::from_utf8_lossy(stdout)
        .lines()
        .filter_map(|line| pattern.captures(line))
        .map(|caps| {
            let path = root.join(&caps[1]);
            let rel = dunce::simplified(&path)
                .strip_prefix(dunce::simplified(root))
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            (
                rel,
                caps[2].parse().unwrap(),
                caps[3].parse().unwrap(),
                format!("clang-tidy/{}", &caps[4]),
            )
        })
        .collect()
}

fn rasp_findings(root: &Path) -> BTreeSet<Key> {
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["lint", "--output-format", "json", "."])
        .current_dir(root)
        .env_remove("RASP_CLANG_TIDY")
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
        .filter(|d| d["rule"].as_str().unwrap().starts_with("clang-tidy/"))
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
fn lint_matches_clang_tidy_with_a_compile_database() {
    let Some(tidy) = official() else {
        return;
    };
    let (_dir, root) = project(true);
    let want = tidy_findings(&tidy, &root, true, DEFAULT_CHECKS);
    assert!(
        want.iter().any(|(path, ..)| path == "src/flag.c"),
        "the database defines FEATURE: {want:?}"
    );
    assert!(want.len() >= 3, "{want:?}");
    assert_eq!(rasp_findings(&root), want);
}

#[test]
fn lint_matches_clang_tidy_when_the_analyzer_is_opted_in() {
    let Some(tidy) = official() else {
        return;
    };
    let (_dir, root) = project(true);
    std::fs::write(
        root.join("rasp.toml"),
        format!("[lint.cpp]\nchecks = \"{ANALYZER_CHECKS}\"\n"),
    )
    .unwrap();
    let want = tidy_findings(&tidy, &root, true, ANALYZER_CHECKS);
    assert!(
        want.iter()
            .any(|(.., rule)| rule.starts_with("clang-tidy/clang-analyzer-")),
        "the analyzer reports the uninitialized return: {want:?}"
    );
    assert_eq!(rasp_findings(&root), want);
}

#[test]
fn lint_matches_clang_tidy_without_a_compile_database() {
    let Some(tidy) = official() else {
        return;
    };
    let (_dir, root) = project(false);
    let want = tidy_findings(&tidy, &root, false, DEFAULT_CHECKS);
    assert!(
        !want.iter().any(|(path, ..)| path == "src/flag.c"),
        "FEATURE is undefined: {want:?}"
    );
    assert!(!want.is_empty(), "{want:?}");
    assert_eq!(rasp_findings(&root), want);
}

#[test]
fn a_config_with_the_removed_temporary_dtors_key_still_applies() {
    let Some(tidy) = official() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(
        root.join(".clang-tidy"),
        "---\nChecks: '-*,bugprone-sizeof-expression'\nAnalyzeTemporaryDtors: false\nCheckOptions:\n  - key: bugprone-sizeof-expression.WarnOnSizeOfPointer\n    value: true\n...\n",
    )
    .unwrap();
    std::fs::write(
        root.join("src/size.c"),
        "int size(int *p) {\n  int unused = 1 / 2;\n  return sizeof(p);\n}\n",
    )
    .unwrap();
    for cached in [true, true, false] {
        let value = lint_json(&root, &tidy, cached);
        assert_eq!(value["summary"]["complete"], true, "{value}");
        let found: Vec<(u64, &str)> = value["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .map(|d| (d["line"].as_u64().unwrap(), d["rule"].as_str().unwrap()))
            .collect();
        assert_eq!(
            found,
            [(3, "clang-tidy/bugprone-sizeof-expression")],
            "{value}"
        );
    }
}

#[test]
fn clang_tidy_file_replaces_the_default_checks() {
    let Some(tidy) = official() else {
        return;
    };
    let (_dir, root) = project(true);
    std::fs::write(
        root.join(".clang-tidy"),
        "Checks: '-*,bugprone-sizeof-expression'\n",
    )
    .unwrap();
    let output = Command::new(&tidy)
        .args(["--quiet", "-p"])
        .arg(root.join("build"))
        .args(FILES.iter().map(|(rel, _)| *rel))
        .current_dir(&root)
        .output()
        .unwrap();
    let want = parse_tidy(&root, &output.stdout);
    let checks: BTreeSet<&str> = want
        .iter()
        .map(|(_, _, _, rule)| rule.as_str())
        .filter(|rule| *rule != "clang-tidy/clang-diagnostic-error")
        .collect();
    assert_eq!(
        checks,
        BTreeSet::from(["clang-tidy/bugprone-sizeof-expression"]),
        "{want:?}"
    );
    assert_eq!(rasp_findings(&root), want);
}

fn alias_project(rules: &str) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let files = [
        ("a.c", "int scale(int x) { return x * 1234; }\n"),
        (
            ".clang-tidy",
            "Checks: '-*,readability-magic-numbers,cppcoreguidelines-avoid-magic-numbers'\nWarningsAsErrors: '*'\n",
        ),
        ("rasp.toml", rules),
    ];
    for (rel, text) in files {
        std::fs::write(root.join(rel), text).unwrap();
    }
    (dir, root)
}

#[test]
fn warnings_as_errors_and_aliases_keep_the_check_name() {
    let Some(tidy) = official() else {
        return;
    };
    let reported = |rules: &str| -> Vec<(String, String)> {
        let (_dir, root) = alias_project(rules);
        lint_json(&root, &tidy, false)["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .map(|d| {
                (
                    d["rule"].as_str().unwrap().to_owned(),
                    d["severity"].as_str().unwrap().to_owned(),
                )
            })
            .collect()
    };
    let found = |rule: &str, severity: &str| vec![(rule.to_owned(), severity.to_owned())];
    assert_eq!(
        reported(""),
        found("clang-tidy/cppcoreguidelines-avoid-magic-numbers", "error")
    );
    assert_eq!(
        reported("[rules]\n\"clang-tidy/readability-magic-numbers\" = \"warn\"\n"),
        found("clang-tidy/readability-magic-numbers", "warn")
    );
    for rule in [
        "readability-magic-numbers",
        "cppcoreguidelines-avoid-magic-numbers",
    ] {
        assert_eq!(
            reported(&format!("[rules]\n\"clang-tidy/{rule}\" = \"off\"\n")),
            []
        );
    }
}

#[test]
fn every_chunk_of_a_large_project_is_reported() {
    let Some(tidy) = official() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    _ = Command::new("git")
        .args(["init", "-q"])
        .current_dir(&root)
        .status()
        .unwrap();
    std::fs::create_dir_all(root.join("src")).unwrap();
    let files: Vec<String> = (0..150).map(|n| format!("src/unit{n:03}.c")).collect();
    for (n, rel) in files.iter().enumerate() {
        std::fs::write(
            root.join(rel),
            format!(
                "int unit{n}(int *p) {{\n{}  return sizeof(p) / sizeof(int *);\n}}\n",
                "\n".repeat(n % 7)
            ),
        )
        .unwrap();
    }
    let output = Command::new(&tidy)
        .args(["--quiet", &format!("--checks={DEFAULT_CHECKS}")])
        .args(&files)
        .arg("--")
        .current_dir(&root)
        .output()
        .unwrap();
    let want = parse_tidy(&root, &output.stdout);
    assert_eq!(
        want.iter()
            .map(|(path, ..)| path.as_str())
            .collect::<BTreeSet<_>>()
            .len(),
        files.len(),
        "{want:?}"
    );
    assert_eq!(rasp_findings(&root), want);
}

#[test]
fn headers_missing_without_a_compile_database_get_one_hint() {
    let Some(tidy) = official() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    std::fs::create_dir_all(root.join("include")).unwrap();
    std::fs::write(root.join("include/size.h"), "int size(void);\n").unwrap();
    for name in ["a.c", "b.c"] {
        std::fs::write(root.join(name), "#include \"size.h\"\n").unwrap();
    }
    let stderr = || {
        let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
            .arg("lint")
            .current_dir(&root)
            .env("RASP_CLANG_TIDY", &tidy)
            .env("RASP_NO_CACHE", "1")
            .env_remove("GITHUB_ACTIONS")
            .output()
            .unwrap();
        String::from_utf8(output.stderr).unwrap()
    };
    let hint = "warning: clang-tidy could not find headers included in 2 files, because there is no compile_commands.json";
    assert_eq!(stderr().matches(hint).count(), 1, "{}", stderr());
    let commands: Vec<serde_json::Value> = ["a.c", "b.c"]
        .iter()
        .map(|name| {
            serde_json::json!({
                "directory": root,
                "file": name,
                "arguments": ["clang", "-I", "include", "-c", name],
            })
        })
        .collect();
    std::fs::write(
        root.join("compile_commands.json"),
        serde_json::to_string(&commands).unwrap(),
    )
    .unwrap();
    assert!(!stderr().contains("compile_commands.json"), "{}", stderr());
}

#[test]
fn clang_tidy_and_oxlint_both_report_in_one_run() {
    let Some(tidy) = official() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    _ = Command::new("git")
        .args(["init", "-q"])
        .current_dir(&root)
        .status()
        .unwrap();
    std::fs::create_dir_all(root.join("src")).unwrap();
    for n in 0..10 {
        std::fs::write(
            root.join(format!("src/unit{n}.c")),
            format!("int unit{n}(int *p) {{ return sizeof(p) / sizeof(int *); }}\n"),
        )
        .unwrap();
    }
    std::fs::write(root.join("src/app.js"), "var x = 1;\ndebugger;\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["lint", "--output-format", "json", "."])
        .current_dir(&root)
        .env("RASP_CLANG_TIDY", &tidy)
        .env("RASP_NO_CACHE", "1")
        .env_remove("GITHUB_ACTIONS")
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!stderr.contains("panicked"), "{stderr}");
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let engines: BTreeSet<&str> = value["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|d| d["rule"].as_str()?.split('/').next())
        .collect();
    assert!(
        engines.contains("clang-tidy") && engines.contains("oxlint"),
        "{engines:?} {stderr}"
    );
}

fn lint_json(root: &Path, tidy: &Path, cached: bool) -> serde_json::Value {
    let cache = root.join(".rasp-test-cache");
    let mut command = Command::new(env!("CARGO_BIN_EXE_rasp"));
    _ = command
        .args(["lint", "--output-format", "json", "."])
        .current_dir(root)
        .env("RASP_CLANG_TIDY", tidy)
        .env("RASP_CACHE_DIR", &cache)
        .env_remove("RASP_NO_CACHE")
        .env_remove("GITHUB_ACTIONS");
    if !cached {
        _ = command.env("RASP_NO_CACHE", "1");
    }
    let output = command.output().unwrap();
    serde_json::from_slice(&output.stdout).unwrap_or_else(|e| {
        panic!(
            "rasp lint printed invalid JSON ({e}): {}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    })
}

#[test]
fn a_header_finding_shared_by_several_files_is_reported_once_cold_warm_and_uncached() {
    let Some(tidy) = official() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    std::fs::create_dir_all(root.join(".git")).unwrap();
    let write = |rel: &str, text: &str| {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    let header = "#pragma once\ninline int size(int *p) { return sizeof(p) / sizeof(int *); }\n";
    write("src/size.hpp", header);
    write(
        ".clang-tidy",
        "Checks: '-*,bugprone-sizeof-expression'\nHeaderFilterRegex: '.*\\.hpp'\n",
    );
    let sources: Vec<String> = (0..6).map(|n| format!("src/u{n}.cpp")).collect();
    for (n, rel) in sources.iter().enumerate() {
        write(
            rel,
            &format!("#include \"size.hpp\"\nint u{n}(int *p) {{ return size(p); }}\n"),
        );
    }
    let official = Command::new(&tidy)
        .arg("--quiet")
        .args(&sources)
        .arg("--")
        .current_dir(&root)
        .output()
        .unwrap();
    let want: Vec<Key> = parse_tidy(&root, &official.stdout).into_iter().collect();
    assert_eq!(want.len(), 1, "{want:?}");
    let findings = |cached: bool| -> Vec<Key> {
        lint_json(&root, &tidy, cached)["diagnostics"]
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
    };
    for cached in [true, true, false] {
        assert_eq!(findings(cached), want, "cached {cached}");
    }
    write("src/size.hpp", &header.replace("/ sizeof(int *)", "/ 2"));
    for cached in [true, false] {
        assert_eq!(findings(cached), [], "cached {cached}");
    }
}

#[test]
fn findings_are_read_when_the_config_asks_for_colours() {
    let Some(tidy) = official() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    std::fs::write(
        root.join(".clang-tidy"),
        "UseColor: true\nChecks: '-*,bugprone-sizeof-expression'\n",
    )
    .unwrap();
    std::fs::write(
        root.join("size.c"),
        "int size(int *p) { return sizeof(p) / sizeof(int *); }\n",
    )
    .unwrap();
    for cached in [true, true, false] {
        let value = lint_json(&root, &tidy, cached);
        let found = value["diagnostics"].as_array().unwrap();
        assert_eq!(found.len(), 1, "{value}");
        assert_eq!(found[0]["rule"], "clang-tidy/bugprone-sizeof-expression");
    }
}

#[test]
fn a_file_clang_tidy_cannot_process_keeps_the_other_files_findings() {
    let Some(tidy) = official() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    _ = Command::new("git")
        .args(["init", "-q"])
        .current_dir(&root)
        .status()
        .unwrap();
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(
        root.join("src/ok.c"),
        "int size(int *p) {\n  return sizeof(p) / sizeof(int *);\n}\n",
    )
    .unwrap();
    std::fs::write(
        root.join("src/table.inl"),
        "static const int table[] = {1, 2, 3};\n",
    )
    .unwrap();
    for cached in [true, true, false] {
        let value = lint_json(&root, &tidy, cached);
        let rules: Vec<(&str, &str)> = value["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .map(|d| (d["path"].as_str().unwrap(), d["rule"].as_str().unwrap()))
            .collect();
        assert_eq!(
            rules,
            [("src/ok.c", "clang-tidy/bugprone-sizeof-expression")],
            "cached {cached}: {value}"
        );
        assert_eq!(value["summary"]["complete"], false, "{value}");
        let failed = value["failed"].as_array().unwrap();
        assert_eq!(failed.len(), 1, "{value}");
        assert_eq!(
            failed[0]["message"],
            "clang-tidy could not lint src/table.inl: unable to handle compilation, expected exactly one compiler job in ''",
            "{value}"
        );
    }
}

#[test]
fn a_nested_clang_tidy_file_that_disables_every_check_silences_only_its_folder() {
    let Some(tidy) = official() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    _ = Command::new("git")
        .args(["init", "-q"])
        .current_dir(&root)
        .status()
        .unwrap();
    let source = "int size(int *p) {\n  return sizeof(p) / sizeof(int *);\n}\n";
    for rel in ["src/a.c", "gen/b.c"] {
        std::fs::create_dir_all(root.join(rel).parent().unwrap()).unwrap();
        std::fs::write(root.join(rel), source).unwrap();
    }
    std::fs::write(root.join("gen/.clang-tidy"), "Checks: '-*'\n").unwrap();
    for root_config in [None, Some("Checks: '-*,bugprone-*'\n")] {
        if let Some(config) = root_config {
            std::fs::write(root.join(".clang-tidy"), config).unwrap();
        }
        for cached in [true, true, false] {
            let value = lint_json(&root, &tidy, cached);
            let rules: Vec<(&str, &str)> = value["diagnostics"]
                .as_array()
                .unwrap()
                .iter()
                .map(|d| (d["path"].as_str().unwrap(), d["rule"].as_str().unwrap()))
                .collect();
            assert_eq!(
                rules,
                [("src/a.c", "clang-tidy/bugprone-sizeof-expression")],
                "root config {root_config:?}, cached {cached}: {value}"
            );
            assert_eq!(
                value["failed"].as_array().map_or(0, Vec::len),
                0,
                "root config {root_config:?}, cached {cached}: {value}"
            );
        }
    }
}
