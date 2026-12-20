use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/loc");

fn tokei() -> Option<PathBuf> {
    let candidates = std::env::var_os("TOKEI")
        .map(PathBuf::from)
        .into_iter()
        .chain([PathBuf::from("tokei")])
        .chain(std::env::home_dir().map(|home| home.join(".cargo/bin/tokei")));
    for candidate in candidates {
        let works = Command::new(&candidate)
            .arg("--version")
            .output()
            .is_ok_and(|out| out.status.success());
        if works {
            return Some(candidate);
        }
    }
    assert!(
        std::env::var_os("CI").is_none(),
        "tokei must be installed in CI to run the parity tests"
    );
    None
}

fn run(program: &Path, args: &[&str], dir: &Path) -> Output {
    Command::new(program)
        .args(args)
        .current_dir(dir)
        .env("NO_COLOR", "1")
        .env_remove("CLICOLOR_FORCE")
        .env_remove("FORCE_COLOR")
        .output()
        .unwrap()
}

fn rasp(args: &[&str], dir: &Path) -> Output {
    let mut full = vec!["loc"];
    full.extend_from_slice(args);
    run(Path::new(env!("CARGO_BIN_EXE_rasp")), &full, dir)
}

fn text(output: &Output) -> String {
    assert!(
        output.status.success(),
        "command failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn slashed(text: &str, separator: &str) -> String {
    if cfg!(windows) {
        text.replace(separator, "/")
    } else {
        text.to_owned()
    }
}

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            _ = std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn fixture_copy() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    copy_tree(Path::new(FIXTURES), dir.path());
    dir
}

fn sort_reports(value: &mut Value) {
    match value {
        Value::Array(items) => {
            for item in items.iter_mut() {
                sort_reports(item);
            }
            items.sort_by_key(|item| item["name"].as_str().unwrap_or_default().to_owned());
        }
        Value::Object(map) => {
            for item in map.values_mut() {
                sort_reports(item);
            }
        }
        _ => {}
    }
}

fn canonical(json: &str) -> BTreeMap<String, Value> {
    let mut value: Value = serde_json::from_str(json).unwrap();
    sort_reports(&mut value);
    value
        .as_object()
        .unwrap()
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect()
}

fn assert_same_json(tokei: &Path, args: &[&str], dir: &Path) {
    let mut json_args = vec!["-o", "json"];
    json_args.extend_from_slice(args);
    let expected = canonical(&slashed(&text(&run(tokei, &json_args, dir)), r"\\"));
    let actual = canonical(&text(&rasp(&json_args, dir)));
    let mismatched: Vec<&String> = expected
        .keys()
        .chain(actual.keys())
        .filter(|key| expected.get(*key) != actual.get(*key))
        .collect();
    assert!(
        mismatched.is_empty(),
        "args {args:?}: languages differ from tokei: {mismatched:?}"
    );
}

fn assert_same_text(tokei: &Path, args: &[&str], dir: &Path) {
    let expected = slashed(&text(&run(tokei, args, dir)), "\\");
    let actual = text(&rasp(args, dir));
    assert_eq!(actual, expected, "args {args:?}: table differs from tokei");
}

#[test]
fn counts_match_tokei_on_every_fixture() {
    let Some(tokei) = tokei() else { return };
    let dir = fixture_copy();
    assert_same_json(&tokei, &[], dir.path());
    for sub in ["data", "embedding", "edge"] {
        assert_same_json(&tokei, &[sub], dir.path());
    }
    assert_same_json(&tokei, &["edge/nested.rs", "data/rust.rs"], dir.path());
}

#[test]
fn filters_match_tokei() {
    let Some(tokei) = tokei() else { return };
    let dir = fixture_copy();
    let cases: [&[&str]; 6] = [
        &["-t", "Rust,Python"],
        &["-t", "Markdown", "-t", "C++"],
        &["-e", "*.md"],
        &["-e", "data", "-e", "*.vue"],
        &["--types=javascript,html"],
        &["-t", "NotALanguage"],
    ];
    for args in cases {
        assert_same_json(&tokei, args, dir.path());
    }
}

fn ignore_tree() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let child = root.join("child");
    std::fs::create_dir_all(root.join(".git")).unwrap();
    std::fs::create_dir_all(child.join(".hidden")).unwrap();
    std::fs::write(child.join("main.rs"), "fn main() {}\n").unwrap();
    std::fs::write(child.join("vcs.rs"), "// vcs\n").unwrap();
    std::fs::write(child.join("dot.py"), "x = 1\n").unwrap();
    std::fs::write(child.join("tokei.go"), "package x\n").unwrap();
    std::fs::write(child.join("parent.c"), "int x;\n").unwrap();
    std::fs::write(child.join(".hidden/secret.js"), "let a;\n").unwrap();
    std::fs::write(child.join(".dotfile.sh"), "echo hi\n").unwrap();
    std::fs::write(root.join(".gitignore"), "vcs.rs\n").unwrap();
    std::fs::write(child.join(".ignore"), "dot.py\n").unwrap();
    std::fs::write(child.join(".tokeignore"), "tokei.go\n").unwrap();
    std::fs::write(root.join(".ignore"), "parent.c\n").unwrap();
    dir
}

#[test]
fn ignore_flags_match_tokei() {
    let Some(tokei) = tokei() else { return };
    let dir = ignore_tree();
    let child = dir.path().join("child");
    let cases: [&[&str]; 7] = [
        &[],
        &["--hidden"],
        &["--no-ignore"],
        &["--no-ignore-vcs"],
        &["--no-ignore-dot"],
        &["--no-ignore-parent"],
        &["--hidden", "--no-ignore-dot", "--no-ignore-vcs"],
    ];
    for args in cases {
        assert_same_json(&tokei, args, &child);
    }
}

#[test]
fn raspignore_is_respected() {
    let dir = ignore_tree();
    let child = dir.path().join("child");
    std::fs::write(child.join(".raspignore"), "main.rs\n").unwrap();
    let out = text(&rasp(&["-o", "json"], &child));
    assert!(!out.contains("main.rs"), "raspignore: {out}");
    let all = text(&rasp(&["-o", "json", "--no-ignore-dot"], &child));
    assert!(all.contains("main.rs"), "no-ignore-dot: {all}");
}

#[test]
fn tables_match_tokei() {
    let Some(tokei) = tokei() else { return };
    let dir = fixture_copy();
    let cases: [&[&str]; 12] = [
        &[],
        &["-C"],
        &["-f"],
        &["-f", "-C"],
        &["-f", "-c", "120"],
        &["-s", "code"],
        &["-s", "files"],
        &["-s", "lines"],
        &["-r", "blanks"],
        &["-r", "comments", "-C"],
        &["-n", "commas"],
        &["-n", "dots", "-c", "90", "-f", "edge"],
    ];
    for args in cases {
        assert_same_text(&tokei, args, dir.path());
    }
    for format in ["underscores", "plain"] {
        assert_same_text(&tokei, &["--num-format", format, "edge"], dir.path());
    }
}

#[test]
fn language_list_matches_tokei() {
    let Some(tokei) = tokei() else { return };
    let dir = tempfile::tempdir().unwrap();
    assert_same_text(&tokei, &["-l"], dir.path());
}

fn sorted_lines(output: &Output) -> Vec<String> {
    let mut lines: Vec<String> = text(output).lines().map(str::to_owned).collect();
    lines.sort();
    lines
}

#[test]
fn streaming_matches_tokei() {
    let Some(tokei) = tokei() else { return };
    let dir = fixture_copy();
    for (mode, separator) in [("simple", "\\"), ("json", r"\\")] {
        let args = ["--streaming", mode, "edge"];
        let mut expected: Vec<String> = sorted_lines(&run(&tokei, &args, dir.path()))
            .iter()
            .map(|line| slashed(line, separator))
            .collect();
        expected.sort();
        assert_eq!(
            sorted_lines(&rasp(&args, dir.path())),
            expected,
            "streaming {mode}"
        );
    }
}

#[test]
fn yaml_output_and_input_round_trip() {
    let dir = fixture_copy();
    let json = text(&rasp(&["-o", "json", "edge"], dir.path()));
    let yaml = text(&rasp(&["-o", "yaml", "edge"], dir.path()));
    let from_yaml: Value = serde_yaml_ng::from_str(&yaml).unwrap();
    let from_json: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(from_yaml, from_json, "yaml mirrors json");

    let saved = dir.path().join("prior.yaml");
    std::fs::write(&saved, &yaml).unwrap();
    let empty = dir.path().join("empty");
    std::fs::create_dir_all(&empty).unwrap();
    let merged = text(&rasp(
        &["-o", "json", "-i", saved.to_str().unwrap(), "empty"],
        dir.path(),
    ));
    assert_eq!(canonical(&merged), canonical(&json), "input replays counts");

    let doubled = text(&rasp(&["-o", "json", "-i", &json, "edge"], dir.path()));
    let doubled: Value = serde_json::from_str(&doubled).unwrap();
    let single: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(
        doubled["Total"]["code"].as_u64().unwrap(),
        single["Total"]["code"].as_u64().unwrap() * 2,
        "input merges with fresh counts"
    );

    let bad = rasp(&["-i", "{not json"], dir.path());
    assert_eq!(bad.status.code(), Some(1), "bad input exit code");
}

#[test]
fn missing_paths_fail_like_tokei() {
    let dir = tempfile::tempdir().unwrap();
    let out = rasp(&["nope"], dir.path());
    assert_eq!(out.status.code(), Some(1), "exit code");
    assert_eq!(
        String::from_utf8_lossy(&out.stderr),
        "Error: 'nope' not found.\n",
        "message"
    );
}

#[test]
fn config_file_overrides_apply() {
    let dir = ignore_tree();
    let child = dir.path().join("child");
    std::fs::write(
        child.join("rasp.toml"),
        "[loc]\nhidden = true\ntypes = [\"JavaScript\", \"Rust\"]\nexclude = [\"main.rs\"]\n",
    )
    .unwrap();
    let out: Value = serde_json::from_str(&text(&rasp(&["-o", "json"], &child))).unwrap();
    let langs: Vec<&String> = out.as_object().unwrap().keys().collect();
    assert_eq!(langs, ["JavaScript", "Total"], "types, hidden and exclude");
}

fn expected_counts(contents: &str) -> Option<[usize; 4]> {
    let head = contents.lines().take(3).collect::<Vec<_>>().join(" ");
    let number = |label: &str| {
        let words: Vec<&str> = head.split_whitespace().collect();
        words.windows(2).find_map(|pair| {
            let word = pair[1].trim_end_matches(',');
            (word == label)
                .then(|| pair[0].parse::<usize>().ok())
                .flatten()
        })
    };
    Some([
        number("lines")?,
        number("code")?,
        number("comments")?,
        number("blanks")?,
    ])
}

#[test]
fn tokei_sample_files_hit_their_documented_counts() {
    let mut checked = 0;
    for sub in ["data", "embedding"] {
        let dir = Path::new(FIXTURES).join(sub);
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            let contents = std::fs::read(&path).unwrap();
            let Some(expected) = expected_counts(&String::from_utf8_lossy(&contents)) else {
                continue;
            };
            if path.file_stem().is_some_and(|stem| stem == "jupyter") {
                continue;
            }
            let out = text(&rasp(&["-o", "json", path.to_str().unwrap()], &dir));
            let value: Value = serde_json::from_str(&out).unwrap();
            let total = &value["Total"];
            let code = usize::try_from(total["code"].as_u64().unwrap()).unwrap();
            let comments = usize::try_from(total["comments"].as_u64().unwrap()).unwrap();
            let blanks = usize::try_from(total["blanks"].as_u64().unwrap()).unwrap();
            assert_eq!(
                [code + comments + blanks, code, comments, blanks],
                expected,
                "{}",
                path.display()
            );
            checked += 1;
        }
    }
    assert!(checked > 190, "checked {checked} sample files");
}
