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
