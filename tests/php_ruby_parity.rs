use std::collections::BTreeSet;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

type Key = (String, u64, u64, String);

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

fn rasp_findings(root: &Path, env: &[(&str, &Path)]) -> BTreeSet<Key> {
    let output = rasp(root, &["lint", "--output-format", "json", "."], env);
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

fn piped(program: &Path, args: &[&str], dir: &Path, text: &str) -> String {
    let mut child = Command::new(program)
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(text.as_bytes())
        .unwrap();
    String::from_utf8(child.wait_with_output().unwrap().stdout).unwrap()
}

const PHP: &[(&str, &str)] = &[
    (
        "mago.toml",
        "[formatter]\nprint-width = 80\n\n[linter.rules]\nno-empty = { enabled = true }\n",
    ),
    (
        "src/Cart.php",
        "<?php\nnamespace App;\nclass Cart{private array $items=array();\npublic function add($item){ if($item == null){return;} $this->items[]=$item; }\npublic function total(){return count($this->items);}}\n",
    ),
    (
        "src/helpers.php",
        "<?php\nfunction money($v){return \"$\".number_format($v,2);}\n$unused = array(1,2,3);\n",
    ),
];

#[test]
fn php_matches_mago() {
    let Some(mago) = official("RASP_PARITY_MAGO", "mago") else {
        return;
    };
    let (_dir, root) = project(PHP);
    let output = Command::new(&mago)
        .args(["lint", "--reporting-format", "json"])
        .args(["src/Cart.php", "src/helpers.php"])
        .current_dir(&root)
        .output()
        .unwrap();
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let want: BTreeSet<Key> = report["issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|issue| {
            let span = &issue["annotations"][0]["span"];
            (
                span["file_id"]["name"].as_str().unwrap().replace('\\', "/"),
                span["start"]["line"].as_u64().unwrap(),
                span["start"]["column"].as_u64().unwrap(),
                format!("mago/{}", issue["code"].as_str().unwrap()),
            )
        })
        .collect();
    assert!(want.len() >= 3, "{want:?}");
    assert_eq!(rasp_findings(&root, &[]), want);

    let output = rasp(&root, &["fmt", "."], &[]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    for (rel, original) in PHP.iter().filter(|(rel, _)| rel.ends_with("php")) {
        let want = piped(
            &mago,
            &["fmt", "--stdin-input", &format!("--stdin-filepath={rel}")],
            &root,
            original,
        );
        let got = std::fs::read_to_string(root.join(rel)).unwrap();
        assert_ne!(got, *original, "{rel} was reformatted");
        assert_eq!(got, want, "{rel} differs from mago fmt");
    }

    let (_fixed_dir, fixed) = project(PHP);
    drop(rasp(&fixed, &["lint", "--fix", "."], &[]));
    let (_expected_dir, expected) = project(PHP);
    _ = Command::new(&mago)
        .args(["lint", "--fix", "src/Cart.php", "src/helpers.php"])
        .current_dir(&expected)
        .status()
        .unwrap();
    let mut changed = 0;
    for (rel, original) in PHP {
        let got = std::fs::read_to_string(fixed.join(rel)).unwrap();
        changed += usize::from(got != *original);
        assert_eq!(
            got,
            std::fs::read_to_string(expected.join(rel)).unwrap(),
            "{rel} differs from mago lint --fix"
        );
    }
    assert!(changed > 0, "mago fixed something");
}

const RUBY: &[(&str, &str)] = &[
    (
        ".rubocop.yml",
        "AllCops:\n  NewCops: enable\n  SuggestExtensions: false\nStyle/StringLiterals:\n  EnforcedStyle: double_quotes\n",
    ),
    (
        "lib/cart.rb",
        "class Cart\n  def initialize( items )\n      @items=items\n  end\n  def total\n    return @items.map { |i| i.price }.sum\n  end\nend\n",
    ),
    ("Gemfile", "source 'https://rubygems.org'\ngem 'rake'\n"),
];

#[test]
fn ruby_matches_rubocop() {
    let Some(rubocop) = official("RASP_PARITY_RUBOCOP", "rubocop") else {
        return;
    };
    let env: &[(&str, &Path)] = &[("RASP_RUBOCOP", &rubocop)];
    let (_dir, root) = project(RUBY);
    let output = Command::new(&rubocop)
        .args([
            "--format=json",
            "--force-exclusion",
            "lib/cart.rb",
            "Gemfile",
        ])
        .current_dir(&root)
        .output()
        .unwrap();
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let mut want = BTreeSet::new();
    for file in report["files"].as_array().unwrap() {
        for offense in file["offenses"].as_array().unwrap() {
            _ = want.insert((
                file["path"].as_str().unwrap().to_owned(),
                offense["location"]["start_line"].as_u64().unwrap(),
                offense["location"]["start_column"].as_u64().unwrap(),
                format!("rubocop/{}", offense["cop_name"].as_str().unwrap()),
            ));
        }
    }
    assert!(
        want.iter().any(|k| k.3 == "rubocop/Style/StringLiterals"),
        "config applies: {want:?}"
    );
    assert_eq!(rasp_findings(&root, env), want);

    let output = rasp(&root, &["fmt", "."], env);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    for (rel, original) in RUBY.iter().filter(|(rel, _)| !rel.starts_with('.')) {
        let want = piped(
            &rubocop,
            &["--fix-layout", "--stderr", "--format=quiet", "--stdin", rel],
            &root,
            original,
        );
        let want = if cfg!(windows) {
            want.replace("\r\n", "\n")
        } else {
            want
        };
        assert_eq!(
            std::fs::read_to_string(root.join(rel)).unwrap(),
            want,
            "{rel} differs from rubocop --fix-layout"
        );
    }
    assert_ne!(
        std::fs::read_to_string(root.join("lib/cart.rb")).unwrap(),
        RUBY[1].1,
        "lib/cart.rb was reformatted"
    );

    let (_fixed_dir, fixed) = project(RUBY);
    drop(rasp(&fixed, &["lint", "--fix", "."], env));
    let (_expected_dir, expected) = project(RUBY);
    _ = Command::new(&rubocop)
        .args(["--autocorrect", "--format=quiet", "lib/cart.rb", "Gemfile"])
        .current_dir(&expected)
        .status()
        .unwrap();
    for (rel, _) in RUBY {
        let want = std::fs::read_to_string(expected.join(rel)).unwrap();
        let want = if cfg!(windows) {
            want.replace("\r\n", "\n")
        } else {
            want
        };
        assert_eq!(
            std::fs::read_to_string(fixed.join(rel)).unwrap(),
            want,
            "{rel} differs from rubocop --autocorrect"
        );
    }
}
