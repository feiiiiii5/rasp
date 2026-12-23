use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

const FILES: &[(&str, &str)] = &[
    (
        "Cargo.toml",
        "[workspace]\nmembers = [\"app\"]\nresolver = \"3\"\n\n[workspace.package]\nedition = \"2024\"\n",
    ),
    (
        "app/Cargo.toml",
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition.workspace = true\n",
    ),
    ("rustfmt.toml", "max_width = 70\n"),
    (
        "app/src/main.rs",
        "mod util;\nfn main(){\n    let v:Vec<i32>=vec![1,2,3];\n    if v.len() == 0 { println!(\"empty\"); }\n    let unused = 5;\n    println!(\"{}\", util::double(v.iter().map(|x| x.clone()).sum()));\n}\n",
    ),
    (
        "app/src/util.rs",
        "pub fn double(x:i32)->i32{ return x*2 }\npub fn label(name: &String) -> String { format!(\"{}\", name) }\n",
    ),
];

const SPLIT_FILES: &[(&str, &str)] = &[
    (
        "Cargo.toml",
        "[workspace]\nmembers = [\"alpha\", \"beta\"]\nresolver = \"3\"\n\n[workspace.package]\nedition = \"2024\"\n",
    ),
    (
        "alpha/Cargo.toml",
        "[package]\nname = \"alpha\"\nversion = \"0.1.0\"\nedition.workspace = true\n",
    ),
    (
        "alpha/src/lib.rs",
        "#![deny(clippy::needless_return)]\npub fn one() -> i32 {\n    return 1;\n}\n",
    ),
    (
        "beta/Cargo.toml",
        "[package]\nname = \"beta\"\nversion = \"0.1.0\"\nedition.workspace = true\n",
    ),
    (
        "beta/src/lib.rs",
        "pub fn two(name: &String) -> usize {\n    name.len()\n}\n",
    ),
];

type Key = (String, u64, u64, String);

fn cargo() -> Option<PathBuf> {
    let found = Command::new("cargo")
        .args(["clippy", "--version"])
        .output()
        .is_ok_and(|o| o.status.success());
    if found {
        return Some(PathBuf::from("cargo"));
    }
    assert!(
        std::env::var_os("CI").is_none(),
        "cargo clippy must be installed in CI"
    );
    None
}

fn project(name: &str) -> (tempfile::TempDir, PathBuf) {
    project_with(name, FILES)
}

fn project_with(name: &str, files: &[(&str, &str)]) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    _ = Command::new("git")
        .args(["init", "-q"])
        .current_dir(&root)
        .status()
        .unwrap();
    for (rel, text) in files {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    std::fs::write(root.join(".gitignore"), format!("/target\n# {name}\n")).unwrap();
    (dir, root)
}

fn rasp(root: &Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(args)
        .current_dir(root)
        .env("CARGO_BUILD_JOBS", "1")
        .env_remove("CARGO_TARGET_DIR")
        .env_remove("GITHUB_ACTIONS")
        .output()
        .unwrap()
}

fn official(cargo: &Path, root: &Path, args: &[&str]) -> std::process::Output {
    Command::new(cargo)
        .args(args)
        .current_dir(root)
        .env("CARGO_BUILD_JOBS", "1")
        .env_remove("CARGO_TARGET_DIR")
        .output()
        .unwrap()
}

#[test]
fn fmt_matches_cargo_fmt() {
    let Some(cargo) = cargo() else {
        return;
    };
    let (_expected_dir, expected) = project("fmt-expected");
    assert!(
        official(&cargo, &expected, &["fmt", "--all"])
            .status
            .success()
    );
    let (_dir, root) = project("fmt");
    let output = rasp(&root, &["fmt", "."]);
    assert!(
        output.status.success(),
        "rasp fmt failed: {}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    for (rel, original) in FILES.iter().filter(|(rel, _)| rel.ends_with("rs")) {
        let got = std::fs::read_to_string(root.join(rel)).unwrap();
        assert_ne!(got, *original, "{rel} was reformatted");
        assert_eq!(
            got,
            std::fs::read_to_string(expected.join(rel)).unwrap(),
            "{rel} differs from cargo fmt"
        );
    }
}

#[test]
fn fmt_leaves_the_files_that_rustfmt_toml_ignores() {
    if cargo().is_none() {
        return;
    }
    let untidy = "pub fn  value( )->i32{ 1 }\n";
    let (_dir, root) = project_with(
        "fmt-ignore",
        &[
            (
                "Cargo.toml",
                "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
            ),
            (
                "rustfmt.toml",
                "ignore = [\"src/generated\", \"/bindings.rs\", \"*_pb.rs\"]\n",
            ),
            ("src/lib.rs", untidy),
            ("src/bindings.rs", untidy),
            ("src/generated/api.rs", untidy),
            ("src/user_pb.rs", untidy),
            ("bindings.rs", untidy),
            ("nested/.rustfmt.toml", "max_width = 80\n"),
            ("nested/user_pb.rs", untidy),
        ],
    );
    let output = rasp(&root, &["fmt", "."]);
    assert!(
        output.status.success(),
        "rasp fmt failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let changed = |rel: &str| std::fs::read_to_string(root.join(rel)).unwrap() != untidy;
    for rel in ["src/lib.rs", "src/bindings.rs", "nested/user_pb.rs"] {
        assert!(changed(rel), "{rel} is formatted");
    }
    for rel in ["src/generated/api.rs", "src/user_pb.rs", "bindings.rs"] {
        assert!(!changed(rel), "{rel} is ignored by rustfmt.toml");
    }
}

fn clippy_findings(cargo: &Path, root: &Path) -> BTreeSet<Key> {
    let output = official(
        cargo,
        root,
        &[
            "clippy",
            "--workspace",
            "--all-targets",
            "--keep-going",
            "--message-format=json",
        ],
    );
    let mut keys = BTreeSet::new();
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        let value: serde_json::Value = serde_json::from_str(line).unwrap();
        if value["reason"] != "compiler-message" {
            continue;
        }
        let message = &value["message"];
        if !matches!(message["level"].as_str(), Some("error" | "warning")) {
            continue;
        }
        let Some(span) = message["spans"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["is_primary"] == true)
        else {
            continue;
        };
        let code = message["code"]["code"].as_str().unwrap_or("rustc");
        let rule = code
            .strip_prefix("clippy::")
            .map_or_else(|| format!("rustc/{code}"), |lint| format!("clippy/{lint}"));
        _ = keys.insert((
            span["file_name"].as_str().unwrap().replace('\\', "/"),
            span["line_start"].as_u64().unwrap(),
            span["column_start"].as_u64().unwrap(),
            rule,
        ));
    }
    keys
}

#[test]
fn fmt_names_the_options_only_nightly_rustfmt_reads() {
    if cargo().is_none() {
        return;
    }
    let version = Command::new("rustfmt").arg("--version").output().unwrap();
    if String::from_utf8_lossy(&version.stdout).contains("nightly") {
        return;
    }
    let (_dir, root) = project_with(
        "nightly-options",
        &[
            (
                "Cargo.toml",
                "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
            ),
            (
                "rustfmt.toml",
                "max_width = 80\ngroup_imports = \"StdExternalCrate\"\nimports_granularity = \"Crate\"\n",
            ),
            ("src/lib.rs", "pub mod other;\npub fn  one() {}\n"),
            ("src/other.rs", "pub fn  two() {}\n"),
            ("broken/src/lib.rs", "pub fn three( {}\n"),
        ],
    );
    let output = rasp(&root, &["fmt", "."]);
    let shown = String::from_utf8_lossy(&output.stdout).into_owned()
        + &String::from_utf8_lossy(&output.stderr);
    let note = "only nightly rustfmt reads group_imports and imports_granularity";
    assert_eq!(shown.matches(note).count(), 1, "one note: {shown}");
    assert!(!shown.contains("max_width"), "stable options work: {shown}");
    assert!(
        !shown.contains("can't set"),
        "the parse error comes without the option warnings: {shown}"
    );
}

fn rasp_findings(root: &Path) -> BTreeSet<Key> {
    let output = rasp(root, &["lint", "--output-format", "json", "."]);
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap_or_else(|e| {
        panic!(
            "rasp lint printed invalid JSON ({e}): {}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    });
    let found: Vec<Key> = value["diagnostics"]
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
        .collect();
    let unique: BTreeSet<Key> = found.iter().cloned().collect();
    assert_eq!(
        found.len(),
        unique.len(),
        "each finding is reported once, like cargo's own output: {found:?}"
    );
    unique
}

#[test]
fn fmt_treats_windows_line_endings_as_cargo_fmt_does() {
    let Some(cargo) = cargo() else {
        return;
    };
    let clean = "pub fn one() -> u8 {\r\n    1\r\n}\r\n";
    let untidy = "pub fn  two() -> u8 {\r\n    2\r\n}\r\n";
    let manifest = "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2024\"\n";
    let marked = "\u{feff}pub fn three() -> u8 {\r\n    3\r\n}\r\n";
    let untidy_marked = "\u{feff}pub fn  four() -> u8 {\n    4\n}\n";
    for style in ["Auto", "Unix", "Windows"] {
        let config = format!("newline_style = \"{style}\"\n");
        let files = [
            ("Cargo.toml", manifest),
            ("rustfmt.toml", config.as_str()),
            (
                "src/lib.rs",
                "pub mod clean;\npub mod marked;\npub mod untidy;\npub mod untidy_marked;\n",
            ),
            ("src/clean.rs", clean),
            ("src/untidy.rs", untidy),
            ("src/marked.rs", marked),
            ("src/untidy_marked.rs", untidy_marked),
        ];
        let (_expected_dir, expected) = project_with("crlf-expected", &files);
        assert!(official(&cargo, &expected, &["fmt"]).status.success());
        let (_dir, root) = project_with("crlf", &files);
        let output = rasp(&root, &["fmt", "src"]);
        assert!(output.status.success(), "{output:?}");
        for (rel, _) in &files[2..] {
            assert_eq!(
                std::fs::read_to_string(root.join(rel)).unwrap(),
                std::fs::read_to_string(expected.join(rel)).unwrap(),
                "{style}: {rel} differs from cargo fmt"
            );
        }
    }
}

#[test]
fn fmt_reads_newline_style_from_the_directory_of_the_file() {
    let Some(cargo) = cargo() else {
        return;
    };
    let script = "fn main() {\r\n    println!(\"hi\");\r\n}\r\n";
    let manifest = "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2024\"\n";
    for (outer, inner) in [("Auto", "Unix"), ("Unix", "Auto")] {
        let above = format!("newline_style = \"{outer}\"\n");
        let beside = format!("newline_style = \"{inner}\"\n");
        let files = [
            ("rustfmt.toml", above.as_str()),
            ("demo/rustfmt.toml", beside.as_str()),
            ("demo/Cargo.toml", manifest),
            ("demo/src/lib.rs", "pub fn one() {}\n"),
            ("demo/build.rs", script),
        ];
        let (_expected_dir, expected) = project_with("crlf-beside-expected", &files);
        assert!(
            official(&cargo, &expected.join("demo"), &["fmt"])
                .status
                .success()
        );
        let (_dir, root) = project_with("crlf-beside", &files);
        let output = rasp(&root, &["fmt", "demo/build.rs"]);
        assert!(output.status.success(), "{output:?}");
        assert_eq!(
            std::fs::read_to_string(root.join("demo/build.rs")).unwrap(),
            std::fs::read_to_string(expected.join("demo/build.rs")).unwrap(),
            "{inner} beside the file, {outer} above it"
        );
    }
}

#[test]
fn lint_matches_cargo_clippy() {
    let Some(cargo) = cargo() else {
        return;
    };
    let (_dir, root) = project("lint");
    let want = clippy_findings(&cargo, &root);
    assert!(
        want.iter().any(|k| k.3.starts_with("clippy/")),
        "clippy lints fire: {want:?}"
    );
    assert!(
        want.iter().any(|k| k.3 == "rustc/unused_variables"),
        "rustc lints fire: {want:?}"
    );
    assert_eq!(rasp_findings(&root), want);
}

#[test]
fn fmt_uses_the_workspace_edition_for_a_test_kept_beside_the_crates() {
    let Some(cargo) = cargo() else {
        return;
    };
    let shared = "use std::{u16::MAX, thread::sleep, thread::Builder};\n";
    let files = [
        (
            "Cargo.toml",
            "[workspace]\nmembers = [\"member\"]\nresolver = \"3\"\n\n[workspace.package]\nedition = \"2024\"\n",
        ),
        (
            "member/Cargo.toml",
            "[package]\nname = \"member\"\nversion = \"0.1.0\"\nedition.workspace = true\n\n[[test]]\nname = \"shared\"\npath = \"../tests/shared.rs\"\n",
        ),
        ("member/src/lib.rs", ""),
        ("tests/shared.rs", shared),
    ];
    let (_expected_dir, expected) = project_with("shared-expected", &files);
    assert!(
        official(&cargo, &expected, &["fmt", "--all"])
            .status
            .success()
    );
    let (_dir, root) = project_with("shared", &files);
    drop(rasp(&root, &["fmt", "tests"]));
    assert_eq!(
        std::fs::read_to_string(root.join("tests/shared.rs")).unwrap(),
        std::fs::read_to_string(expected.join("tests/shared.rs")).unwrap()
    );
}

#[test]
fn fmt_uses_the_edition_a_workspace_root_package_inherits_from_itself() {
    if cargo().is_none() {
        return;
    }
    let source = "use std::{u8, u16};\n\npub fn first(value: Option<u8>) -> u8 {\n    if let Some(value) = value\n        && value > 1\n    {\n        return value;\n    }\n    0\n}\n";
    let (_dir, root) = project_with(
        "root-package",
        &[
            (
                "Cargo.toml",
                "[workspace]\nmembers = [\"member\"]\n\n[workspace.package]\nedition = \"2024\"\n\n[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition.workspace = true\n",
            ),
            ("src/lib.rs", source),
            (
                "member/Cargo.toml",
                "[package]\nname = \"member\"\nversion = \"0.1.0\"\nedition.workspace = true\n",
            ),
            ("member/src/lib.rs", source),
            (
                "apart/Cargo.toml",
                "[package]\nname = \"apart\"\nversion = \"0.1.0\"\nedition.workspace = true\nworkspace = \"../other\"\n",
            ),
            ("apart/src/lib.rs", source),
            (
                "other/Cargo.toml",
                "[workspace]\nmembers = [\"../apart\"]\n\n[workspace.package]\nedition = \"2024\"\n",
            ),
        ],
    );
    let output = rasp(&root, &["fmt", "--check", "."]);
    assert!(
        output.status.success(),
        "files cargo fmt calls clean are left alone: {}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn lint_reports_crates_checked_after_a_failing_one() {
    let Some(cargo) = cargo() else {
        return;
    };
    let (_dir, root) = project_with("split", SPLIT_FILES);
    let want = clippy_findings(&cargo, &root);
    assert!(
        want.iter().any(|k| k.0 == "beta/src/lib.rs"),
        "the crate after the failing one is checked: {want:?}"
    );
    assert_eq!(rasp_findings(&root), want);
}

const UNTIDY: &str = "pub fn owned(name: &str) -> String {\n    return name.to_owned();\n}\n";

#[test]
fn lint_fix_writes_only_the_files_it_was_given() {
    if cargo().is_none() {
        return;
    }
    let (_dir, root) = project_with(
        "fix-scope",
        &[
            (
                "Cargo.toml",
                "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
            ),
            (
                "src/lib.rs",
                "pub mod asked;\npub mod generated;\npub mod other;\n",
            ),
            ("src/asked.rs", UNTIDY),
            ("src/generated.rs", UNTIDY),
            ("src/other.rs", UNTIDY),
        ],
    );
    std::fs::write(root.join(".gitignore"), "/target\n/src/generated.rs\n").unwrap();
    let read = |rel: &str| std::fs::read_to_string(root.join(rel)).unwrap();
    let opened = std::fs::File::open(root.join("src/asked.rs")).unwrap();
    drop(rasp(&root, &["lint", "--fix", "src/asked.rs"]));
    assert_ne!(read("src/asked.rs"), UNTIDY);
    assert_eq!(std::io::read_to_string(opened).unwrap(), UNTIDY);
    assert_eq!(read("src/other.rs"), UNTIDY);
    assert_eq!(read("src/generated.rs"), UNTIDY);
    drop(rasp(&root, &["lint", "--fix", "."]));
    assert_ne!(read("src/other.rs"), UNTIDY);
    assert_eq!(read("src/generated.rs"), UNTIDY);
}

#[test]
fn lint_fix_takes_back_a_fix_that_stops_a_target_from_compiling() {
    if cargo().is_none() {
        return;
    }
    let library = "use std::fmt::Debug;\n\npub mod asked;\n\npub fn one() -> u8 {\n    1\n}\n\n#[cfg(test)]\nmod tests {\n    use super::*;\n\n    fn show<T: Debug>(value: T) -> String {\n        format!(\"{value:?}\")\n    }\n\n    #[test]\n    fn shows() {\n        assert_eq!(show(one()), \"1\");\n    }\n}\n";
    let (_dir, root) = project_with(
        "fix-breaks",
        &[
            (
                "Cargo.toml",
                "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
            ),
            ("src/lib.rs", library),
            ("src/asked.rs", UNTIDY),
        ],
    );
    drop(rasp(&root, &["lint", "--fix", "."]));
    assert_ne!(
        std::fs::read_to_string(root.join("src/asked.rs")).unwrap(),
        UNTIDY
    );
    assert_eq!(
        std::fs::read_to_string(root.join("src/lib.rs")).unwrap(),
        library
    );
}

#[test]
fn lint_fix_matches_cargo_clippy_fix() {
    let Some(cargo) = cargo() else {
        return;
    };
    let (_expected_dir, expected) = project("fix-expected");
    drop(official(
        &cargo,
        &expected,
        &[
            "clippy",
            "--workspace",
            "--all-targets",
            "--message-format=json",
            "--fix",
            "--allow-dirty",
            "--allow-staged",
            "--allow-no-vcs",
        ],
    ));
    let (_dir, root) = project("fix");
    drop(rasp(&root, &["lint", "--fix", "."]));
    let mut changed = 0;
    for (rel, original) in FILES {
        let got = std::fs::read_to_string(root.join(rel)).unwrap();
        changed += usize::from(got != *original);
        assert_eq!(
            got,
            std::fs::read_to_string(expected.join(rel)).unwrap(),
            "{rel} differs from cargo clippy --fix"
        );
    }
    assert!(changed > 0, "clippy fixed something");
}

const STALE_FILES: &[(&str, &str)] = &[
    (
        "Cargo.toml",
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\nhelper = { path = \"helper\" }\n",
    ),
    (
        "Cargo.lock",
        "version = 4\n\n[[package]]\nname = \"demo\"\nversion = \"0.1.0\"\n",
    ),
    (
        "src/lib.rs",
        "pub fn one() -> usize {\n    helper::one()\n}\n",
    ),
    (
        "helper/Cargo.toml",
        "[package]\nname = \"helper\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    ),
    (
        "helper/src/lib.rs",
        "pub fn one() -> usize {\n    return 1;\n}\n",
    ),
];

fn git_in(root: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .args(["-c", "user.email=dev@example.com", "-c", "user.name=Dev"])
        .args(args)
        .current_dir(root)
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}");
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn lint_leaves_the_tree_alone_and_says_a_lockfile_is_out_of_date() {
    if cargo().is_none() {
        return;
    }
    let (_dir, root) = project_with("stale", STALE_FILES);
    drop(git_in(&root, &["add", "-A"]));
    drop(git_in(&root, &["commit", "-qm", "init"]));
    let cache = tempfile::tempdir().unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["lint", "--output-format", "json", "."])
        .current_dir(&root)
        .env("CARGO_BUILD_JOBS", "1")
        .env("RASP_CACHE_DIR", cache.path())
        .env_remove("CARGO_TARGET_DIR")
        .env_remove("GITHUB_ACTIONS")
        .output()
        .unwrap();
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let rules: Vec<(&str, &str)> = value["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| (d["rule"].as_str().unwrap(), d["path"].as_str().unwrap()))
        .collect();
    assert!(rules.contains(&("cargo/lockfile", "Cargo.lock")), "{value}");
    assert!(
        rules.contains(&("clippy/needless_return", "helper/src/lib.rs")),
        "{value}"
    );
    assert_eq!(
        git_in(&root, &["status", "--porcelain", "--untracked-files=all"]),
        ""
    );
}

fn rasp_cached(root: &Path, cache: &Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(args)
        .current_dir(root)
        .env("CARGO_BUILD_JOBS", "1")
        .env("RASP_CACHE_DIR", cache)
        .env_remove("CARGO_TARGET_DIR")
        .env_remove("GITHUB_ACTIONS")
        .output()
        .unwrap()
}

#[test]
fn cache_clean_removes_the_cargo_builds_lint_made() {
    if cargo().is_none() {
        return;
    }
    let (_dir, root) = project_with("builds", STALE_FILES);
    let cache = tempfile::tempdir().unwrap();
    let builds = cache.path().join("cargo-target");
    let stats = |root: &Path| -> serde_json::Value {
        serde_json::from_slice(
            &rasp_cached(root, cache.path(), &["cache", "stats", "--json"]).stdout,
        )
        .unwrap()
    };
    drop(rasp_cached(&root, cache.path(), &["lint", "."]));
    assert!(builds.is_dir(), "the helper crate builds in the cache");
    let before = stats(&root);
    assert_eq!(before["cargo_builds"]["count"], 1, "{before}");
    assert!(
        before["cargo_builds"]["bytes"].as_u64().unwrap() > 0,
        "{before}"
    );
    let text =
        String::from_utf8_lossy(&rasp_cached(&root, cache.path(), &["cache", "stats"]).stdout)
            .into_owned();
    assert!(text.contains("cargo     1 build, "), "{text}");
    let cleaned = rasp_cached(&root, cache.path(), &["cache", "clean"]);
    let cleaned = String::from_utf8_lossy(&cleaned.stdout);
    assert!(cleaned.contains("removed cargo builds in "), "{cleaned}");
    assert_eq!(stats(&root)["cargo_builds"]["count"], 0);
    drop(rasp_cached(&root, cache.path(), &["lint", "."]));
    assert!(builds.is_dir(), "built again");
    let (_other, other) = project_with("other", FILES);
    drop(rasp_cached(
        &other,
        cache.path(),
        &["cache", "clean", "--all"],
    ));
    assert!(!builds.exists(), "--all removes every cargo build");
}

#[test]
fn lint_builds_an_ignored_target_in_the_cache_not_the_project() {
    if cargo().is_none() {
        return;
    }
    let (_dir, root) = project_with("ignored", FILES);
    std::fs::write(root.join("tool.py"), "import os\n").unwrap();
    let cache = tempfile::tempdir().unwrap();
    drop(rasp_cached(&root, cache.path(), &["lint", "."]));
    assert!(!root.join("target").exists(), "no build in the project");
    assert!(
        !root.join(".ruff_cache").exists(),
        "no ruff cache in the project"
    );
    assert!(
        cache.path().join("cargo-target").is_dir(),
        "the build is in the cache"
    );
    assert!(
        cache.path().join("ruff").is_dir(),
        "ruff's cache is in the cache"
    );
    let stats: serde_json::Value = serde_json::from_slice(
        &rasp_cached(&root, cache.path(), &["cache", "stats", "--json"]).stdout,
    )
    .unwrap();
    assert_eq!(stats["cargo_builds"]["count"], 1, "{stats}");
    assert!(stats["ruff_bytes"].as_u64().unwrap() > 0, "{stats}");
    drop(rasp_cached(&root, cache.path(), &["cache", "clean"]));
    assert!(
        !cache.path().join("ruff").exists(),
        "cache clean removes ruff's cache"
    );
}

#[test]
fn lint_reuses_a_target_the_project_already_has() {
    if cargo().is_none() {
        return;
    }
    let (_dir, root) = project_with("existing", FILES);
    std::fs::create_dir_all(root.join("target")).unwrap();
    let cache = tempfile::tempdir().unwrap();
    drop(rasp_cached(&root, cache.path(), &["lint", "."]));
    assert!(
        root.join("target/debug").is_dir(),
        "clippy used the existing target"
    );
    let builds = std::fs::read_dir(cache.path().join("cargo-target"))
        .into_iter()
        .flatten()
        .flatten()
        .flat_map(|repo| {
            std::fs::read_dir(repo.path())
                .into_iter()
                .flatten()
                .flatten()
        })
        .filter(|entry| entry.path().is_dir())
        .count();
    assert_eq!(builds, 0, "no second build in the cache");
}
