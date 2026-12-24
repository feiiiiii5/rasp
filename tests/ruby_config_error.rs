use std::path::{Path, PathBuf};
use std::process::{Command, Output};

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

fn rasp(rubocop: &Path, dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(args)
        .env("RASP_RUBOCOP", rubocop)
        .env_remove("BUNDLE_GEMFILE")
        .current_dir(dir)
        .output()
        .unwrap()
}

#[test]
fn a_config_rubocop_refuses_is_reported_once() {
    let Some(rubocop) = official("RASP_PARITY_RUBOCOP", "rubocop") else {
        return;
    };
    let project = tempfile::tempdir().unwrap();
    let write = |name: &str, text: &str| std::fs::write(project.path().join(name), text).unwrap();
    write(".rubocop.yml", "Style/TrailingComma:\n  Enabled: false\n");
    write(
        "Gemfile.lock",
        "GEM\n  remote: https://rubygems.org/\n  specs:\n    rubocop (0.35.0)\n      rainbow (>= 1.99.1)\n",
    );
    for index in 0..9 {
        write(&format!("f{index}.rb"), "x  = 1\n");
    }
    let hint = "locked to RuboCop 0.35.0, which `bundle exec rasp` runs";

    let output = rasp(&rubocop, project.path(), &["fmt", "."]);
    let shown = String::from_utf8_lossy(&output.stdout) + String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(2), "{shown}");
    assert_eq!(shown.matches("has been removed").count(), 1, "{shown}");
    assert_eq!(shown.matches(hint).count(), 1, "{shown}");
    assert!(shown.contains("failed .rubocop.yml"), "{shown}");
    assert!(!shown.contains("f0.rb"), "{shown}");

    let output = rasp(&rubocop, project.path(), &["lint", "."]);
    let shown = String::from_utf8_lossy(&output.stdout) + String::from_utf8_lossy(&output.stderr);
    assert!(shown.contains(hint), "{shown}");
}

#[test]
fn a_nested_config_rubocop_refuses_stops_only_its_own_files() {
    let Some(rubocop) = official("RASP_PARITY_RUBOCOP", "rubocop") else {
        return;
    };
    let project = tempfile::tempdir().unwrap();
    let write = |name: &str, text: &str| std::fs::write(project.path().join(name), text).unwrap();
    write("Gemfile", "");
    write(".rubocop.yml", "AllCops:\n  NewCops: disable\n");
    std::fs::create_dir_all(project.path().join("a")).unwrap();
    write("a/.rubocop.yml", "Style/TrailingComma:\n  Enabled: false\n");
    for index in 0..40 {
        write(&format!("a/f{index}.rb"), "x  = 1\n");
        write(&format!("f{index}.rb"), "x  = 1\n");
    }

    let output = rasp(&rubocop, project.path(), &["fmt", "."]);
    let shown = String::from_utf8_lossy(&output.stdout) + String::from_utf8_lossy(&output.stderr);
    assert_eq!(shown.matches("has been removed").count(), 1, "{shown}");
    for index in 0..40 {
        let read = |name: String| std::fs::read_to_string(project.path().join(name)).unwrap();
        assert_eq!(read(format!("a/f{index}.rb")), "x  = 1\n", "{shown}");
        assert_eq!(read(format!("f{index}.rb")), "x = 1\n", "{shown}");
    }
}
