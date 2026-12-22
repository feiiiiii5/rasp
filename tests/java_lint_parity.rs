use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

type Key = (String, u64, u64, String);

fn parity(var: &str) -> Option<PathBuf> {
    if let Some(path) = std::env::var_os(var) {
        return Some(PathBuf::from(path));
    }
    assert!(
        std::env::var_os("CI").is_none(),
        "{var} must point at the official tool in CI"
    );
    None
}

const FILES: &[(&str, &str)] = &[
    (
        "src/main/java/demo/App.java",
        "package demo;\nimport java.util.List;\npublic class App {\n  public static void main(String[] args){ int x=1; if(x==1){} System.out.println(\"hi\"); }\n}\n",
    ),
    (
        "src/main/java/demo/Box.java",
        "package demo;\n\nclass Box {\n    private int Value;\n    void set(int v) { try { Value = v; } catch (Exception e) {} }\n}\n",
    ),
];

fn project(config: Option<&str>) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    _ = Command::new("git")
        .args(["init", "-q"])
        .current_dir(&root)
        .status()
        .unwrap();
    for (rel, text) in FILES {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    if let Some(config) = config {
        std::fs::write(root.join("rasp.toml"), config).unwrap();
    }
    (dir, root)
}

fn rasp(root: &Path, java: &Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(args)
        .current_dir(root)
        .env("RASP_JAVA", java)
        .env_remove("RASP_CHECKSTYLE")
        .env_remove("RASP_PMD")
        .env_remove("RASP_GOOGLE_JAVA_FORMAT_JAR")
        .env_remove("GITHUB_ACTIONS")
        .output()
        .unwrap()
}

fn rasp_findings(root: &Path, java: &Path, prefix: &str) -> BTreeSet<Key> {
    let output = rasp(root, java, &["lint", "--output-format", "json", "."]);
    assert!(
        output.status.code().is_some_and(|code| code < 2),
        "rasp lint failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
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
        .filter(|d| d["rule"].as_str().unwrap().starts_with(prefix))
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

fn relative(root: &Path, path: &str) -> String {
    let path = root.join(path);
    dunce::simplified(&path)
        .strip_prefix(dunce::simplified(root))
        .unwrap_or(&path)
        .to_string_lossy()
        .replace('\\', "/")
}

#[test]
fn lint_matches_checkstyle() {
    let (Some(java), Some(jar)) = (parity("RASP_PARITY_JAVA"), parity("RASP_PARITY_CHECKSTYLE"))
    else {
        return;
    };
    let (_dir, root) = project(None);
    let output = Command::new(&java)
        .arg("-jar")
        .arg(&jar)
        .args(["-c", "/google_checks.xml"])
        .args(FILES.iter().map(|(rel, _)| *rel))
        .current_dir(&root)
        .output()
        .unwrap();
    let pattern =
        regex::Regex::new(r"^\[(?:WARN|ERROR|INFO)\] (.+?):(\d+):(?:(\d+):)? .* \[(\w+)\]$")
            .unwrap();
    let want: BTreeSet<Key> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| pattern.captures(line))
        .map(|caps| {
            (
                relative(&root, &caps[1]),
                caps[2].parse().unwrap(),
                caps.get(3).map_or(1, |m| m.as_str().parse().unwrap()),
                format!("checkstyle/{}", &caps[4]),
            )
        })
        .collect();
    assert!(want.len() >= 5, "{want:?}");
    assert_eq!(rasp_findings(&root, &java, "checkstyle/"), want);
}

#[test]
fn lint_over_many_chunks_matches_one_checkstyle_run() {
    let (Some(java), Some(jar)) = (parity("RASP_PARITY_JAVA"), parity("RASP_PARITY_CHECKSTYLE"))
    else {
        return;
    };
    let (_dir, root) = project(None);
    let names: Vec<String> = (0..600)
        .map(|n| format!("src/main/java/demo/many/Item{n}.java"))
        .collect();
    std::fs::create_dir_all(root.join("src/main/java/demo/many")).unwrap();
    for (n, name) in names.iter().enumerate() {
        std::fs::write(
            root.join(name),
            format!(
                "package demo.many;\nimport java.util.List;\npublic class Item{n} {{\n  int Value{n};\n  void set(int v){{ if(v==1){{}} Value{n}=v; }}\n}}\n"
            ),
        )
        .unwrap();
    }
    let output = Command::new(&java)
        .arg("-jar")
        .arg(&jar)
        .args(["-c", "/google_checks.xml"])
        .args(FILES.iter().map(|(rel, _)| *rel))
        .args(&names)
        .current_dir(&root)
        .output()
        .unwrap();
    let pattern =
        regex::Regex::new(r"^\[(?:WARN|ERROR|INFO)\] (.+?):(\d+):(?:(\d+):)? .* \[(\w+)\]$")
            .unwrap();
    let want: BTreeSet<Key> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| pattern.captures(line))
        .map(|caps| {
            (
                relative(&root, &caps[1]),
                caps[2].parse().unwrap(),
                caps.get(3).map_or(1, |m| m.as_str().parse().unwrap()),
                format!("checkstyle/{}", &caps[4]),
            )
        })
        .collect();
    let files: BTreeSet<&str> = want.iter().map(|key| key.0.as_str()).collect();
    assert_eq!(
        files.len(),
        names.len() + FILES.len(),
        "every file has findings"
    );
    assert_eq!(rasp_findings(&root, &java, "checkstyle/"), want);
}

#[test]
fn lint_matches_pmd() {
    let (Some(java), Some(pmd)) = (parity("RASP_PARITY_JAVA"), parity("RASP_PARITY_PMD")) else {
        return;
    };
    let (_dir, root) = project(Some("[lint.java]\nengine = \"pmd\"\n"));
    let output = Command::new(&pmd)
        .args([
            "check",
            "--no-cache",
            "--no-progress",
            "-f",
            "json",
            "-R",
            "rulesets/java/quickstart.xml",
            "-d",
        ])
        .arg(
            FILES
                .iter()
                .map(|(rel, _)| *rel)
                .collect::<Vec<_>>()
                .join(","),
        )
        .current_dir(&root)
        .env("JAVA_HOME", java.parent().unwrap().parent().unwrap())
        .output()
        .unwrap();
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap_or_else(|e| {
        panic!(
            "pmd printed invalid JSON ({e}): {}",
            String::from_utf8_lossy(&output.stderr)
        )
    });
    let mut want = BTreeSet::new();
    for file in report["files"].as_array().unwrap() {
        for violation in file["violations"].as_array().unwrap() {
            _ = want.insert((
                relative(&root, file["filename"].as_str().unwrap()),
                violation["beginline"].as_u64().unwrap(),
                violation["begincolumn"].as_u64().unwrap(),
                format!("pmd/{}", violation["rule"].as_str().unwrap()),
            ));
        }
    }
    assert!(want.len() >= 3, "{want:?}");
    assert_eq!(rasp_findings(&root, &java, "pmd/"), want);
}

#[test]
fn jvm_format_matches_the_native_build() {
    let (Some(java), Some(native)) = (
        parity("RASP_PARITY_JAVA"),
        parity("RASP_PARITY_GOOGLE_JAVA_FORMAT"),
    ) else {
        return;
    };
    let (_dir, root) = project(Some("[fmt.java]\nruntime = \"jvm\"\n"));
    let output = rasp(&root, &java, &["fmt", "."]);
    assert!(
        output.status.success(),
        "rasp fmt failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    for (rel, original) in FILES {
        let expected = Command::new(&native)
            .arg("-")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .and_then(|mut child| {
                use std::io::Write as _;
                child.stdin.take().unwrap().write_all(original.as_bytes())?;
                child.wait_with_output()
            })
            .unwrap();
        let got = std::fs::read_to_string(root.join(rel)).unwrap();
        assert_ne!(got, *original, "{rel} was reformatted");
        assert_eq!(got, String::from_utf8(expected.stdout).unwrap(), "{rel}");
    }
}

#[test]
fn pmd_reads_a_path_with_a_comma() {
    let Some(java) = parity("RASP_PARITY_JAVA") else {
        return;
    };
    let (_dir, root) = project(Some("[lint.java]\nengine = \"pmd\"\n"));
    let named = "src/main/java/demo/a,b/Box.java";
    std::fs::create_dir_all(root.join("src/main/java/demo/a,b")).unwrap();
    std::fs::write(root.join(named), FILES[1].1).unwrap();
    let found = rasp_findings(&root, &java, "pmd/");
    let at = |path: &str| -> BTreeSet<(u64, u64, String)> {
        found
            .iter()
            .filter(|key| key.0 == path)
            .map(|key| (key.1, key.2, key.3.clone()))
            .collect()
    };
    let want = at("src/main/java/demo/Box.java");
    assert!(!want.is_empty(), "PMD reports the plain path");
    assert_eq!(at(named), want);
}
