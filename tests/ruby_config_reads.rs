use std::path::PathBuf;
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

#[test]
fn rubocop_reads_the_config_of_a_project_once_for_a_batch() {
    let Some(rubocop) = official("RASP_PARITY_RUBOCOP", "rubocop") else {
        return;
    };
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    let write = |name: &str, text: &str| std::fs::write(root.join(name), text).unwrap();
    write(
        ".rubocop.yml",
        "# <% File.write(File.join(ENV.fetch('READS'), 'reads'), 'x', mode: 'a') %>\nAllCops:\n  NewCops: disable\n",
    );
    for index in 0..64 {
        write(&format!("f{index}.rb"), "x  = 1\n");
    }
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "."])
        .env("RASP_RUBOCOP", rubocop)
        .env("RAYON_NUM_THREADS", "1")
        .env("READS", root)
        .env_remove("BUNDLE_GEMFILE")
        .current_dir(root)
        .output()
        .unwrap();
    let shown = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{shown}");
    assert_eq!(
        std::fs::read_to_string(root.join("f9.rb")).unwrap(),
        "x = 1\n"
    );
    let reads = std::fs::read_to_string(root.join("reads")).unwrap().len();
    assert!(reads < 16, "{reads}");
}

#[test]
fn folders_that_load_the_same_code_share_a_run() {
    let Some(rubocop) = official("RASP_PARITY_RUBOCOP", "rubocop") else {
        return;
    };
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    let write = |name: String, text: &str| {
        let path = root.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write(
        ".rubocop.yml".into(),
        "require: ./cop.rb\nLayout/IndentationWidth:\n  Width: 4\n",
    );
    write(
        "cop.rb".into(),
        "File.write(File.join(ENV.fetch('READS'), 'reads'), 'x', mode: 'a')\n",
    );
    let source = "def f\n x\nend\n";
    for index in 0..32 {
        write(
            format!("d{index}/.rubocop.yml"),
            "inherit_from: ../.rubocop.yml\n",
        );
        write(format!("d{index}/f.rb"), source);
    }
    write(
        "narrow/.rubocop.yml".into(),
        "Layout/IndentationWidth:\n  Width: 2\n",
    );
    write("narrow/f.rb".into(), source);
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "."])
        .env("RASP_RUBOCOP", rubocop)
        .env("RAYON_NUM_THREADS", "1")
        .env("READS", root)
        .env_remove("BUNDLE_GEMFILE")
        .current_dir(root)
        .output()
        .unwrap();
    let shown = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{shown}");
    let read = |name: &str| std::fs::read_to_string(root.join(name)).unwrap();
    assert_eq!(read("d9/f.rb"), "def f\n    x\nend\n");
    assert_eq!(read("narrow/f.rb"), "def f\n  x\nend\n");
    assert!(read("reads").len() < 12, "{}", read("reads"));
}
