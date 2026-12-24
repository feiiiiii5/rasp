use std::path::{Path, PathBuf};
use std::process::Command;

fn official(env: &str, name: &str) -> Option<PathBuf> {
    if let Some(path) = std::env::var_os(env) {
        return Some(PathBuf::from(path));
    }
    assert!(
        std::env::var_os("CI").is_none(),
        "{env} must point at the official {name} in CI"
    );
    None
}

fn project(files: &[(&str, &str)]) -> (tempfile::TempDir, PathBuf) {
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
    (dir, root)
}

fn rasp(root: &Path, args: &[&str], env: &[(&str, &Path)]) -> std::process::Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_rasp"));
    _ = command
        .args(args)
        .current_dir(root)
        .env_remove("RASP_MAGO")
        .env_remove("GITHUB_ACTIONS");
    for (key, value) in env {
        _ = command.env(key, value);
    }
    command.output().unwrap()
}

#[test]
fn ruby_files_excluded_in_rubocop_yml_stay_as_written() {
    let Some(rubocop) = official("RASP_PARITY_RUBOCOP", "rubocop") else {
        return;
    };
    let env: &[(&str, &Path)] = &[("RASP_RUBOCOP", &rubocop)];
    let source = "x  =  1\nputs  x\n";
    for args in [["fmt", "."].as_slice(), &["lint", "--fix", "."]] {
        let (_dir, root) = project(&[
            (
                ".rubocop.yml",
                "AllCops:\n  Exclude:\n    - db/schema.rb\n    - gen/**/*\n",
            ),
            ("db/schema.rb", source),
            ("gen/deep/a.rb", source),
            ("lib/a.rb", source),
        ]);
        drop(rasp(&root, args, env));
        let read = |rel: &str| std::fs::read_to_string(root.join(rel)).unwrap();
        assert_eq!(read("lib/a.rb"), "x = 1\nputs x\n", "{args:?}");
        assert_eq!(read("db/schema.rb"), source, "{args:?}");
        assert_eq!(read("gen/deep/a.rb"), source, "{args:?}");
    }
}

#[test]
fn an_exclude_of_a_shared_config_counts_from_the_folder_of_the_project() {
    let Some(rubocop) = official("RASP_PARITY_RUBOCOP", "rubocop") else {
        return;
    };
    let env: &[(&str, &Path)] = &[("RASP_RUBOCOP", &rubocop)];
    let source = "x  =  1\nputs  x\n";
    let config = "inherit_from: config/shared.yml\n";
    let shared = "AllCops:\n  Exclude:\n    - db/*schema.rb\n";
    let files = [
        (".rubocop.yml", config),
        ("Gemfile", ""),
        ("config/shared.yml", shared),
        ("db/schema.rb", source),
        ("lib/a.rb", source),
        ("lib/.rubocop.yml", "inherit_from: ../.rubocop.yml\n"),
        ("api/.rubocop.yml", config),
        ("api/Gemfile", ""),
        ("api/config/shared.yml", shared),
        ("api/db/schema.rb", source),
        ("api/lib/a.rb", source),
        ("services/x/.rubocop.yml", config),
        ("services/x/config/shared.yml", shared),
        ("services/x/db/schema.rb", source),
    ];
    for args in [["fmt", "."].as_slice(), &["lint", "--fix", "."]] {
        let (_dir, root) = project(&files);
        drop(rasp(&root, args, env));
        let read = |rel: &str| std::fs::read_to_string(root.join(rel)).unwrap();
        for rel in ["db/schema.rb", "api/db/schema.rb"] {
            assert_eq!(read(rel), source, "{args:?} {rel}");
        }
        if args[0] == "fmt" {
            assert_eq!(read("services/x/db/schema.rb"), source, "{args:?}");
        }
        for rel in ["lib/a.rb", "api/lib/a.rb"] {
            assert_eq!(read(rel), "x = 1\nputs x\n", "{args:?} {rel}");
        }
    }
    let (_dir, root) = project(&files);
    let output = rasp(&root, &["lint", "--output-format", "json", "."], env);
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let paths: std::collections::BTreeSet<&str> = report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|found| found["rule"].as_str().unwrap().starts_with("rubocop/"))
        .map(|found| found["path"].as_str().unwrap())
        .collect();
    let expected = [
        "Gemfile",
        "api/Gemfile",
        "api/lib/a.rb",
        "lib/a.rb",
        "services/x/db/schema.rb",
    ];
    assert!(
        paths.iter().all(|path| expected.contains(path)),
        "{paths:?}"
    );
    assert!(paths.contains("api/lib/a.rb"), "{paths:?}");
    for (rel, expected) in [
        ("api/db/schema.rb", source),
        ("api/lib/a.rb", "x = 1\nputs x\n"),
    ] {
        let mut child = Command::new(env!("CARGO_BIN_EXE_rasp"))
            .args(["fmt", "--stdin-filepath", rel])
            .current_dir(&root)
            .env("RASP_RUBOCOP", &rubocop)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        std::io::Write::write_all(&mut child.stdin.take().unwrap(), source.as_bytes()).unwrap();
        let output = child.wait_with_output().unwrap();
        assert_eq!(String::from_utf8_lossy(&output.stdout), expected, "{rel}");
    }
}

#[test]
fn a_changed_rubocop_options_file_formats_the_files_again() {
    let Some(rubocop) = official("RASP_PARITY_RUBOCOP", "rubocop") else {
        return;
    };
    let env: &[(&str, &Path)] = &[("RASP_RUBOCOP", &rubocop)];
    let source = "x  =  1\nputs  x\n";
    let (_dir, root) = project(&[
        (".rubocop.yml", "AllCops:\n  NewCops: disable\n"),
        (".rubocop", "--except\nLayout\n"),
        ("lib/a.rb", source),
    ]);
    let read = || std::fs::read_to_string(root.join("lib/a.rb")).unwrap();
    drop(rasp(&root, &["fmt", "lib"], env));
    assert_eq!(read(), source);
    std::fs::remove_file(root.join(".rubocop")).unwrap();
    drop(rasp(&root, &["fmt", "lib"], env));
    assert_eq!(read(), "x = 1\nputs x\n");
}
