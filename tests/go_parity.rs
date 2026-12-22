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

const FMT_DIRS: &[&str] = &["src/cmd/compile", "src/go", "src/net", "test"];

const VARIANTS: &[fn(&str) -> String] = &[
    str::to_owned,
    |text| {
        text.lines()
            .flat_map(|line| [line.trim_start(), "\r\n"])
            .collect()
    },
    |text| {
        text.replace(", ", ",")
            .replace(" = ", "=")
            .replace(" {\n", "{\n\n\n\n")
    },
    |text| {
        text.replace('(', "( /* a */")
            .replace("\n\t", "\n // b\n   ")
    },
];

fn go_files(dir: &Path, files: &mut Vec<PathBuf>) {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            go_files(&path, files);
        } else if path.extension().is_some_and(|extension| extension == "go") {
            files.push(path);
        }
    }
}

fn rejected(stderr: &[u8]) -> BTreeSet<String> {
    String::from_utf8_lossy(stderr)
        .lines()
        .filter_map(|line| Some(line.split_once(".go:")?.0.to_owned() + ".go"))
        .collect()
}

fn settled_gofmt(gofmt: &Path, dir: &Path, flags: &[&str]) {
    let run = |mode: &str| {
        Command::new(gofmt)
            .args(flags)
            .args([mode, "."])
            .current_dir(dir)
            .output()
            .unwrap()
    };
    let read = |name: &str| std::fs::read_to_string(dir.join(name)).unwrap();
    let mut unusable = rejected(&run("-l").stderr);
    let mut first: std::collections::BTreeMap<String, String> = std::collections::BTreeMap::new();
    for _ in 0..10 {
        let output = run("-l");
        let changing: Vec<String> = String::from_utf8(output.stdout)
            .unwrap()
            .lines()
            .map(str::to_owned)
            .collect();
        for name in rejected(&output.stderr) {
            if unusable.insert(name.clone())
                && let Some(source) = first.get(&name)
            {
                std::fs::write(dir.join(&name), source).unwrap();
            }
        }
        if changing.is_empty() {
            return;
        }
        for name in changing {
            let source = read(&name);
            _ = first.entry(name).or_insert(source);
        }
        drop(run("-w"));
    }
    for name in String::from_utf8(run("-l").stdout).unwrap().lines() {
        std::fs::write(dir.join(name), &first[name]).unwrap();
    }
}

fn go_root(go: &Path) -> PathBuf {
    let output = Command::new(go).args(["env", "GOROOT"]).output().unwrap();
    PathBuf::from(String::from_utf8(output.stdout).unwrap().trim())
}

fn check_go_tree(config: &str, flags: &[&str]) {
    let (Some(gofmt), Some(go)) = (
        official("RASP_PARITY_GOFMT", "gofmt"),
        official("RASP_PARITY_GO", "go"),
    ) else {
        return;
    };
    let tree = go_root(&go);
    let mut files = Vec::new();
    for dir in FMT_DIRS {
        go_files(&tree.join(dir), &mut files);
    }
    let (_ours, ours) = project(&[("rasp.toml", config)]);
    let (_theirs, theirs) = project(&[]);
    let mut names = Vec::new();
    for path in &files {
        let Ok(text) = std::fs::read_to_string(path) else {
            continue;
        };
        let variant = names.len() % VARIANTS.len();
        let name = format!("file{}.go", names.len());
        let text = VARIANTS[variant](&text);
        std::fs::write(ours.join(&name), &text).unwrap();
        std::fs::write(theirs.join(&name), &text).unwrap();
        names.push((name, path));
    }
    assert!(names.len() >= 2000, "only {} Go files found", names.len());
    settled_gofmt(&gofmt, &theirs, flags);
    drop(rasp(&ours, &["fmt", "."], None));
    let different: Vec<String> = names
        .iter()
        .filter(|(name, _)| {
            std::fs::read(ours.join(name)).unwrap() != std::fs::read(theirs.join(name)).unwrap()
        })
        .map(|(name, path)| format!("{name} {}", path.display()))
        .collect();
    assert!(
        different.is_empty(),
        "{} of {} files differ from gofmt: {:#?}",
        different.len(),
        names.len(),
        different.iter().take(20).collect::<Vec<_>>()
    );
}

#[test]
fn fmt_matches_gofmt_on_the_go_tree() {
    check_go_tree("", &[]);
}

#[test]
fn fmt_matches_gofmt_simplify_on_the_go_tree() {
    check_go_tree("[fmt.go]\nsimplify = true\n", &["-s"]);
}

#[test]
fn fmt_names_a_file_it_leaves_alone_once() {
    let source = "package p\n\ntype I interface {\n\tm() //go:build x\n\terror\n}\n";
    let (_dir, root) = project(&[("a.go", source)]);
    let output = rasp(&root, &["fmt", "a.go"], None);
    let printed = String::from_utf8_lossy(&output.stdout).into_owned()
        + &String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(2), "{printed}");
    assert_eq!(printed.matches("a.go").count(), 1, "{printed}");
    assert!(
        printed.contains("a.go  formatting would change the meaning of the code"),
        "{printed}"
    );
}

#[test]
fn fmt_reports_syntax_errors() {
    let source = "package main\nfunc {\n";
    let (_dir, root) = project(&[("broken.go", source)]);
    let output = rasp(&root, &["fmt", "broken.go"], None);
    assert!(!output.status.success(), "syntax errors fail");
    let printed = String::from_utf8_lossy(&output.stdout).into_owned()
        + &String::from_utf8_lossy(&output.stderr);
    assert!(
        printed.contains("broken.go:2:6: expected 'IDENT', found '{'"),
        "{printed}"
    );
    assert_eq!(
        std::fs::read_to_string(root.join("broken.go")).unwrap(),
        source,
        "a file with a syntax error is left as it was"
    );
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
    diagnostics(&rasp(
        root,
        &["lint", "--output-format", "json", "."],
        Some(go),
    ))
}

fn diagnostics(output: &std::process::Output) -> BTreeSet<Key> {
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

const VET_PACKAGES: [&str; 12] = [
    "appends",
    "assign",
    "atomic",
    "bool",
    "buildtag",
    "deadcode",
    "directive",
    "method",
    "nilfunc",
    "structtag",
    "tagtest",
    "unused",
];

const VET_SOURCES: &[(&str, &str)] = &[
    (
        "timing/timing.go",
        "package timing\n\nimport (\n\t\"fmt\"\n\t\"time\"\n)\n\nfunc Run() {\n\tstart := time.Now()\n\tdefer fmt.Println(time.Since(start))\n}\n",
    ),
    (
        "timing/timing_test.go",
        "package timing\n\nimport \"testing\"\n\nfunc Testrun(t *testing.T) {}\n\nfunc TestRun(t *testing.T) {}\n\nfunc ExampleRun_Bad() {}\n",
    ),
];

const BUILT_IN_ANALYZERS: [&str; 13] = [
    "appends",
    "assign",
    "atomic",
    "bools",
    "buildtag",
    "defers",
    "directive",
    "nilfunc",
    "stdmethods",
    "structtag",
    "tests",
    "unreachable",
    "unusedresult",
];

#[test]
fn lint_without_go_matches_go_vet() {
    let Some(go) = official("RASP_PARITY_GO", "go") else {
        return;
    };
    let source = go_root(&go).join("src/cmd/vet/testdata");
    let (_dir, root) = project(VET_SOURCES);
    for package in VET_PACKAGES {
        std::fs::create_dir_all(root.join(package)).unwrap();
        for entry in std::fs::read_dir(source.join(package)).unwrap() {
            let entry = entry.unwrap();
            let name = entry.file_name();
            if name.to_string_lossy().ends_with(".go") {
                _ = std::fs::copy(entry.path(), root.join(package).join(name)).unwrap();
            }
        }
    }
    let needs_types = |(path, line, _, rule): &Key| {
        let text = std::fs::read_to_string(root.join(path)).unwrap();
        let (_, line) = (1..)
            .zip(text.lines())
            .find(|(number, _)| number == line)
            .unwrap();
        match &**rule {
            "govet/assign" => line.contains(']'),
            "govet/unusedresult" => line.contains(".String()") || line.contains(".Error()"),
            _ => false,
        }
    };
    let want: BTreeSet<Key> = vet_findings(&go, &root)
        .into_iter()
        .filter(|key| {
            BUILT_IN_ANALYZERS
                .iter()
                .any(|analyzer| key.3 == format!("govet/{analyzer}"))
        })
        .filter(|key| !needs_types(key))
        .collect();
    for analyzer in BUILT_IN_ANALYZERS {
        let rule = format!("govet/{analyzer}");
        assert!(want.iter().any(|key| key.3 == rule), "{rule} in {want:?}");
    }
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["lint", "--output-format", "json", "."])
        .current_dir(&root)
        .env_remove("RASP_GO")
        .env("PATH", root.join("no-programs"))
        .output()
        .unwrap();
    assert_eq!(diagnostics(&output), want);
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
