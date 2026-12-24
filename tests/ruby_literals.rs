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
fn ruby_literals_keep_their_text() {
    let Some(rubocop) = official("RASP_PARITY_RUBOCOP", "rubocop") else {
        return;
    };
    let env: &[(&str, &Path)] = &[("RASP_RUBOCOP", &rubocop)];
    let kept = "usage = \"a  \n  b\"\npattern = /a \nb/x\nquoted = 'a\t\n#{b}'\nmixed = <<~TEXT\n\tone\n        two\nTEXT\nputs usage, pattern, quoted, mixed\n";
    let tabs = "text = <<~TEXT\n\tone\n\ttwo\nTEXT\nputs text  \n";
    for args in [["fmt", "."].as_slice(), &["lint", "--fix", "."]] {
        let (_dir, root) = project(&[
            (
                ".rubocop.yml",
                "Style:\n  Enabled: false\nLint:\n  Enabled: false\n",
            ),
            ("lib/kept.rb", kept),
            ("lib/tabs.rb", tabs),
            ("lib/code.rb", "puts \"a  #{[1,  \n             2]}\"\n"),
        ]);
        drop(rasp(&root, args, env));
        let read = |rel: &str| std::fs::read_to_string(root.join(rel)).unwrap();
        assert_eq!(read("lib/kept.rb"), kept, "{args:?}");
        assert_eq!(
            read("lib/tabs.rb"),
            "text = <<~TEXT\n  one\n  two\nTEXT\nputs text\n",
            "{args:?}"
        );
        assert_eq!(
            read("lib/code.rb"),
            "puts \"a  #{[1,\n            2]}\"\n",
            "{args:?}"
        );
    }
}
