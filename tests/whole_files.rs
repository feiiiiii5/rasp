#![cfg(unix)]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use rayon::prelude::*;

type Files = BTreeMap<String, Vec<u8>>;

const PYTHON: &str = "x=1\nif x==None: print('a')\nimport os\n";
const RUBY: &str = "a = [1,2]\nputs \"b\" if a==nil\nx = lambda { |y| y }\n";
const PHP: &str = "$a = array(1,2); if (!$a) { print(1); }\n";
const DART: &str = "void fVALUE() { var a = \"é😀\"; print(a); print(\"b\"); }\n";
const KOTLIN: &str = "fun fVALUE( a:Int )=a+1;\n";

fn repeated(text: &str, times: usize) -> String {
    (0..times)
        .map(|n| text.replace("VALUE", &n.to_string()))
        .collect()
}

fn builtin() -> Vec<(&'static str, String)> {
    vec![
        ("pyproject.toml", "[project]\nname='a'\nversion='1'\ndependencies=['b','a']\n[tool.ruff.lint]\nselect=['ALL']\n".to_owned()),
        ("a.py", repeated(PYTHON, 30)),
        ("a.js", repeated("const  aVALUE  =  {a:0XFF}\n", 60)),
        ("a.css", repeated("a{color:red;b:c}\n", 80)),
        ("a.md", repeated(concat!("* reci", "eve VALUE   \n"), 80)),
        ("a.json", format!("{{{}}}", vec!["\"a\":[1,2]"; 90].join(","))),
        ("a.yaml", repeated("aVALUE:   [1,2]\n", 80)),
        ("a.go", format!("package a\n{}", repeated("func  fVALUE( ) {   }\n", 60))),
        ("a.txt", repeated(concat!("trailing reci", "eve   \n"), 60)),
        (".oxlintrc.json", "{ \"rules\": { \"unicorn/number-literal-case\": \"error\" } }\n".to_owned()),
    ]
}

fn project(files: &[(&str, String)]) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::create_dir_all(root.join(".git")).unwrap();
    for (name, text) in files {
        fs::write(root.join(name), text).unwrap();
    }
    (dir, root)
}

fn run(root: &Path, blocks: Option<usize>, args: &str, env: &[(&str, PathBuf)]) -> String {
    let cap = blocks.map_or_else(String::new, |blocks| {
        format!("trap '' XFSZ; ulimit -f {blocks}; ")
    });
    let mut command = Command::new("sh");
    _ = command
        .args(["-c", &format!("{cap}exec \"$RASP\" {args}")])
        .current_dir(root)
        .env("RASP", env!("CARGO_BIN_EXE_rasp"))
        .env("RASP_NO_CACHE", "1")
        .env("NO_COLOR", "1")
        .env("LLVM_PROFILE_FILE", "/dev/null")
        .env_remove("GITHUB_ACTIONS")
        .envs(env.iter().map(|(key, value)| (key, value)));
    let output = command.output().unwrap();
    format!(
        "{}{}{}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

fn read(root: &Path) -> Files {
    fs::read_dir(root)
        .unwrap()
        .map(|entry| entry.unwrap())
        .filter(|entry| !entry.file_type().unwrap().is_dir())
        .map(|entry| {
            let name = entry.file_name().into_string().unwrap();
            (name, fs::read(entry.path()).unwrap())
        })
        .collect()
}

fn old_or_new(files: &[(&str, String)], args: &str, env: &[(&str, PathBuf)], caps: &[usize]) {
    let (_dir, root) = project(files);
    let before = read(&root);
    let open: Vec<(String, fs::File)> = before
        .keys()
        .map(|name| (name.clone(), fs::File::open(root.join(name)).unwrap()))
        .collect();
    let said = run(&root, None, args, env);
    let after = read(&root);
    assert!(before != after, "{args} changed nothing: {said}");
    for (name, file) in open {
        let seen = std::io::read_to_string(file).unwrap();
        assert!(
            seen.as_bytes() == before[&name],
            "{args} wrote into {name} instead of replacing it"
        );
    }
    caps.par_iter().for_each(|blocks| {
        let (_dir, root) = project(files);
        let said = run(&root, Some(*blocks), args, env);
        let left = read(&root);
        assert_eq!(
            left.keys().collect::<Vec<_>>(),
            before.keys().collect::<Vec<_>>(),
            "{args} with files of up to {blocks} blocks: {said}"
        );
        for (name, text) in left {
            assert!(
                text == before[&name] || text == after[&name],
                "{args} with files of up to {blocks} blocks left {name} neither old nor new: {said}"
            );
        }
    });
}

#[test]
fn a_disk_that_fills_up_leaves_the_old_or_the_new_text() {
    let caps: Vec<usize> = (0..14).collect();
    for args in [
        "fmt .",
        "lint --fix .",
        "lint --add-noqa .",
        "check --fix .",
        "spell --fix .",
    ] {
        old_or_new(&builtin(), args, &[], &caps);
    }
}

fn official(key: &str) -> Option<PathBuf> {
    let found = std::env::var_os(key).map(PathBuf::from);
    assert!(
        found.is_some() || std::env::var_os("CI").is_none(),
        "{key} must point at the official tool in CI"
    );
    found
}

const CAPS: [usize; 5] = [0, 1, 4, 16, 4096];

#[test]
fn rubocop_leaves_the_old_or_the_new_text() {
    let Some(rubocop) = official("RASP_PARITY_RUBOCOP") else {
        return;
    };
    let files = [("a.rb", repeated(RUBY, 100)), ("b.rb", RUBY.to_owned())];
    old_or_new(&files, "lint --fix .", &[("RASP_RUBOCOP", rubocop)], &CAPS);
}

#[test]
fn mago_leaves_the_old_or_the_new_text() {
    let Some(mago) = official("RASP_PARITY_MAGO") else {
        return;
    };
    let files = [
        ("a.php", format!("<?php\n{}", repeated(PHP, 100))),
        (
            "b.php",
            format!("<?php\r\n\r\n{}", PHP.replace('\n', "\r\n")),
        ),
        ("c.php", format!("<?php\n{}", PHP.trim_end())),
    ];
    old_or_new(&files, "lint --fix .", &[("RASP_MAGO", mago)], &CAPS);
}

#[test]
fn dart_leaves_the_old_or_the_new_text() {
    let Some(dart) = official("RASP_PARITY_DART") else {
        return;
    };
    let files = [
        (
            "pubspec.yaml",
            "name: demo\nenvironment:\n  sdk: ^3.0.0\n".to_owned(),
        ),
        (
            "analysis_options.yaml",
            "linter:\n  rules: [prefer_single_quotes, prefer_final_locals]\n".to_owned(),
        ),
        ("a.dart", repeated(DART, 100)),
        ("b.dart", repeated(DART, 1).replace('\n', "\r\n")),
    ];
    old_or_new(&files, "lint --fix .", &[("RASP_DART", dart)], &CAPS);
}

#[test]
fn ktlint_leaves_the_old_or_the_new_text() {
    let (Some(ktlint), Some(java)) = (official("RASP_PARITY_KTLINT"), official("RASP_PARITY_JAVA"))
    else {
        return;
    };
    let files = [("A.kt", repeated(KOTLIN, 100)), ("B.kt", KOTLIN.to_owned())];
    let env = [("RASP_KTLINT", ktlint), ("RASP_JAVA", java)];
    old_or_new(&files, "lint --fix .", &env, &CAPS);
}

#[test]
fn swiftlint_leaves_the_old_or_the_new_text() {
    let Some(swiftlint) = official("RASP_PARITY_SWIFTLINT") else {
        return;
    };
    let files = [("a.swift", repeated("let aVALUE : Int=1 ;\n", 100))];
    let env = [("RASP_SWIFTLINT", swiftlint)];
    old_or_new(&files, "lint --fix .", &env, &CAPS);
}
