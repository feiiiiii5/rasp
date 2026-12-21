use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use regex::Regex;
use serde_json::Value;

const RUNS_AT_MAX: usize = 4;
const UNREADABLE: usize = 6;

fn write(root: &Path, rel: &str, bytes: &[u8]) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

fn tree(root: &Path) {
    write(
        root,
        "src/merge.ts",
        b"<<<<<<< HEAD\nexport const a = 1;\n=======\nexport const a = 2;\n>>>>>>> other\n",
    );
    write(
        root,
        "src/merge.py",
        b"<<<<<<< HEAD\na = 1\n=======\na = 2\n>>>>>>> other\n",
    );
    write(root, "src/imports.py", b"import os\nimport os\n");
    write(root, "src/app.ts", b"debugger;\nvar a = 1; var a = 2;\n");
    for index in 1..=UNREADABLE {
        write(
            root,
            &format!("src/bad{index}.ts"),
            b"export const v = \"\xff\xfe\";\n",
        );
    }
}

struct Report {
    args: Vec<String>,
    file: Option<PathBuf>,
}

fn plain(args: &[&str]) -> Report {
    Report {
        args: args.iter().map(ToString::to_string).collect(),
        file: None,
    }
}

fn reports(out: &Path) -> Vec<Report> {
    let mut all = vec![
        plain(&["lint", "."]),
        plain(&["lint", "--output-format", "json", "."]),
        plain(&["lint", "--output-format", "sarif", "."]),
        plain(&["lint", "--output-format", "github", "."]),
    ];
    for command in ["doctor", "check"] {
        all.push(plain(&[command, "."]));
        for format in ["json", "sarif", "github"] {
            all.push(plain(&[command, "--format", format, "."]));
        }
    }
    let file = out.join("lint.json");
    let mut written = plain(&["lint", "--output-format", "json", "-o"]);
    written.args.push(file.to_string_lossy().into_owned());
    written.args.push(".".to_owned());
    written.file = Some(file);
    all.push(written);
    all
}

fn run(root: &Path, report: &Report, threads: usize) -> String {
    if let Some(file) = &report.file {
        drop(std::fs::remove_file(file));
    }
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(&report.args)
        .current_dir(root)
        .env("NO_COLOR", "1")
        .env("RASP_NO_CACHE", "1")
        .env("RASP_OFFLINE", "1")
        .env("RAYON_NUM_THREADS", threads.to_string())
        .env("GIT_CEILING_DIRECTORIES", root.parent().unwrap())
        .env_remove("CI")
        .env_remove("GITHUB_ACTIONS")
        .env_remove("GITHUB_STEP_SUMMARY")
        .env_remove("GITHUB_TOKEN")
        .env_remove("RASP_CACHE_DIR")
        .output()
        .unwrap();
    let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    if let Some(file) = &report.file {
        text.push_str(&std::fs::read_to_string(file).unwrap());
    }
    _ = writeln!(text, "exit {:?}", output.status.code());
    untimed(&text)
}

fn untimed(text: &str) -> String {
    let duration = Regex::new(r#""durationMs":\s*[0-9.eE+-]+"#).unwrap();
    let elapsed = Regex::new(r"\bin [0-9.]+ ?(?:ms|s|µs)\b").unwrap();
    let text = duration.replace_all(text, r#""durationMs": 0"#);
    elapsed.replace_all(&text, "in 0ms").into_owned()
}

fn most_threads() -> usize {
    std::thread::available_parallelism().map_or(8, |n| n.get().max(2))
}

fn json(text: &str) -> Value {
    let start = text.find('{').unwrap();
    let end = text.rfind('}').unwrap();
    serde_json::from_str(text.get(start..=end).unwrap()).unwrap()
}

#[test]
fn every_report_is_byte_identical_across_runs_and_thread_counts() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("tree");
    tree(&root);
    let max = most_threads();
    let mut differences = Vec::new();
    for report in reports(temp.path()) {
        let first = run(&root, &report, 1);
        for attempt in 0..RUNS_AT_MAX {
            let again = run(&root, &report, max);
            if again != first {
                differences.push(format!(
                    "rasp {} at {max} threads, run {attempt}, differs from 1 thread:\n--- 1 thread\n{first}\n--- {max} threads\n{again}",
                    report.args.join(" ")
                ));
                break;
            }
        }
    }
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}

#[test]
fn ties_at_one_position_break_on_engine_then_rule() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("tree");
    tree(&root);
    let doctor = json(&run(
        &root,
        &plain(&["doctor", "--format", "json", "."]),
        most_threads(),
    ));
    let at_merge: Vec<&str> = doctor["findings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| f["path"] == "src/merge.ts" && f["line"] == 1 && f["column"] == 1)
        .map(|f| f["rule"].as_str().unwrap())
        .collect();
    assert_eq!(at_merge, ["conflict-markers", "eslint/oxlint"]);

    let lint = json(&run(
        &root,
        &plain(&["lint", "--output-format", "json", "."]),
        most_threads(),
    ));
    let diagnostics = lint["diagnostics"].as_array().unwrap();
    let at_import: Vec<&str> = diagnostics
        .iter()
        .filter(|d| d["path"] == "src/imports.py" && d["line"] == 2 && d["column"] == 8)
        .map(|d| d["rule"].as_str().unwrap())
        .collect();
    assert_eq!(at_import, ["ruff/F401", "ruff/F811"]);
    let unreadable: Vec<&str> = diagnostics
        .iter()
        .filter(|d| {
            d["message"]
                .as_str()
                .is_some_and(|m| m.starts_with("Failed to open file"))
        })
        .map(|d| d["path"].as_str().unwrap())
        .collect();
    let expected: Vec<String> = (1..=UNREADABLE)
        .map(|index| format!("src/bad{index}.ts"))
        .collect();
    assert_eq!(unreadable, expected);
}
