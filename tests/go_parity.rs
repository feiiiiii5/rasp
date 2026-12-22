use std::collections::BTreeSet;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn official(env: &str, name: &str) -> Option<PathBuf> {
    if let Some(path) = std::env::var_os(env) {
        return Some(PathBuf::from(path));
    }
    assert!(
        std::env::var_os("CI").is_none(),
        "{env} must point at the official {name} binary in CI"
    );
    None
}

const SOURCES: &[(&str, &str)] = &[
    ("go.mod", "module example.com/demo\n\ngo 1.27\n"),
    (
        "main.go",
        "package main\nimport (\"fmt\"\n\"os\")\nfunc main(){\nx:=[]int{1,2,3}\nfor i,_:=range x{fmt.Printf(\"%d\\n\",\"oops\",i)}\nif len(os.Args)>1{ return }\n\tvar s []string = []string{}\n_=s\n}\n",
    ),
    (
        "internal/util/util.go",
        "package util\n\n// Sum adds.\nfunc Sum(a,b int)int{return a+b}\ntype T struct{ A int `json:\"a\"`;B string}\nfunc (t T) Copy() T { var u T; u = u; return t }\n",
    ),
];

fn project(extra: &[(&str, &str)]) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    _ = Command::new("git")
        .args(["init", "-q"])
        .current_dir(&root)
        .status()
        .unwrap();
    for (rel, text) in SOURCES.iter().chain(extra) {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    (dir, root)
}

fn rasp(root: &Path, args: &[&str], go: Option<&Path>) -> std::process::Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_rasp"));
    _ = command
        .args(args)
        .current_dir(root)
        .env_remove("RASP_GOFMT")
        .env_remove("GITHUB_ACTIONS");
    match go {
        Some(go) => _ = command.env("RASP_GO", go),
        None => _ = command.env_remove("RASP_GO"),
    }
    command.output().unwrap()
}

fn gofmt(gofmt: &Path, text: &str, flags: &[&str]) -> String {
    let mut child = Command::new(gofmt)
        .args(flags)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(text.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success(), "gofmt failed");
    String::from_utf8(output.stdout).unwrap()
}

fn check_fmt(config: &str, flags: &[&str]) {
    let Some(official) = official("RASP_PARITY_GOFMT", "gofmt") else {
        return;
    };
    let (_dir, root) = project(&[("rasp.toml", config)]);
    let output = rasp(&root, &["fmt", "."], None);
    assert!(
        output.status.success(),
        "rasp fmt failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    for (rel, text) in SOURCES.iter().filter(|(rel, _)| *rel != "go.mod") {
        let got = std::fs::read_to_string(root.join(rel)).unwrap();
        assert_ne!(got, *text, "{rel} was reformatted");
        assert_eq!(
            got,
            gofmt(&official, text, flags),
            "{rel} differs from gofmt"
        );
    }
    let output = rasp(&root, &["fmt", "--check", "."], None);
    assert!(output.status.success(), "formatted Go passes --check");
}

#[test]
fn fmt_matches_gofmt() {
    check_fmt("", &[]);
}

#[test]
fn fmt_matches_gofmt_simplify() {
    check_fmt("[fmt.go]\nsimplify = true\n", &["-s"]);
}

#[test]
fn fmt_reports_syntax_errors() {
    if official("RASP_PARITY_GOFMT", "gofmt").is_none() {
        return;
    }
    let (_dir, root) = project(&[("broken.go", "package main\nfunc {\n")]);
    let output = rasp(&root, &["fmt", "--check", "broken.go"], None);
    assert!(!output.status.success(), "syntax errors fail");
}

type Key = (String, u64, u64, String);

fn vet_findings(go: &Path, root: &Path) -> BTreeSet<Key> {
    let output = Command::new(go)
        .args(["vet", "-json", "./..."])
        .current_dir(root)
        .output()
        .unwrap();
    let stdout = String::from_utf8(output.stdout).unwrap();
    let stderr = String::from_utf8(output.stderr).unwrap();
    let json: String = stdout
        .lines()
        .chain(stderr.lines())
        .filter(|line| !line.starts_with('#'))
        .collect::<Vec<_>>()
        .join("\n");
    let mut keys = BTreeSet::new();
    for value in serde_json::Deserializer::from_str(&json).into_iter::<serde_json::Value>() {
        let value = value.unwrap();
        for analyzers in value.as_object().unwrap().values() {
            for (analyzer, items) in analyzers.as_object().unwrap() {
                for item in items.as_array().unwrap() {
                    let posn = item["posn"].as_str().unwrap();
                    let mut parts = posn.rsplitn(3, ':');
                    let column: u64 = parts.next().unwrap().parse().unwrap();
                    let line: u64 = parts.next().unwrap().parse().unwrap();
                    let file = PathBuf::from(parts.next().unwrap());
                    let rel = dunce::simplified(&file)
                        .strip_prefix(dunce::simplified(root))
                        .unwrap_or(&file)
                        .to_string_lossy()
                        .replace('\\', "/");
                    _ = keys.insert((rel, line, column, format!("govet/{analyzer}")));
                }
            }
        }
    }
    keys
}

fn rasp_findings(root: &Path, go: &Path) -> BTreeSet<Key> {
    let output = rasp(root, &["lint", "--output-format", "json", "."], Some(go));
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

#[test]
fn lint_matches_go_vet() {
    let Some(go) = official("RASP_PARITY_GO", "go") else {
        return;
    };
    let (_dir, root) = project(&[]);
    let want = vet_findings(&go, &root);
    assert!(want.len() >= 2, "the corpus triggers go vet: {want:?}");
    assert_eq!(rasp_findings(&root, &go), want);
}

#[test]
fn lint_reports_untidy_go_mod() {
    let Some(go) = official("RASP_PARITY_GO", "go") else {
        return;
    };
    let (_dir, root) = project(&[(
        "go.sum",
        "example.com/unused v1.0.0 h1:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=\n",
    )]);
    let tidy = Command::new(&go)
        .args(["mod", "tidy", "-diff"])
        .current_dir(&root)
        .output()
        .unwrap();
    assert!(
        !tidy.status.success(),
        "go mod tidy -diff sees the stale go.sum line"
    );
    let found = rasp_findings(&root, &go);
    assert!(
        found.contains(&("go.mod".to_owned(), 1, 1, "gomod/tidy".to_owned())),
        "{found:?}"
    );
}
