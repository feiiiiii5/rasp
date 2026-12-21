use std::path::Path;
use std::process::{Command, Output};

use serde_json::Value;

const CLEARED_ENV: [&str; 6] = [
    "RASP_LYCHEE",
    "RASP_LINT_JSON",
    "GITHUB_ACTIONS",
    "CLAUDECODE",
    "AI_AGENT",
    "CLAUDE_CODE_ENTRYPOINT",
];

const SCHEMA_FORMATS: [&str; 8] = [
    "json", "sarif", "junit", "gitlab", "github", "concise", "unix", "pylint",
];

struct Engine {
    prefix: &'static str,
    flag: &'static str,
    files: &'static [(&'static str, &'static str)],
    native_rule: &'static str,
}

const OXLINT: Engine = Engine {
    prefix: "oxlint/",
    flag: "--format",
    files: &[
        ("b.js", "debugger;\nconst unusedB = 1;\n"),
        ("a.js", "const unusedA = 1;\ndebugger;\n"),
        ("c.ts", "debugger;\n"),
    ],
    native_rule: "eslint(no-debugger)",
};

const RUFF: Engine = Engine {
    prefix: "ruff/",
    flag: "--output-format",
    files: &[
        ("b.py", "import sys\nimport os\n"),
        ("a.py", "import os\n"),
        ("c.py", "import json\n"),
    ],
    native_rule: "F401",
};

fn project(engine: &Engine) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let status = Command::new("git")
        .args(["init", "-q"])
        .current_dir(dir.path())
        .status()
        .unwrap();
    assert!(status.success());
    for (rel, text) in engine.files {
        std::fs::write(dir.path().join(rel), text).unwrap();
    }
    dir
}

fn lint(root: &Path, args: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_rasp"));
    _ = command
        .arg("lint")
        .args(args)
        .current_dir(root)
        .env("NO_COLOR", "1")
        .env("RASP_NO_CACHE", "1")
        .env("RASP_TOOLS_DIR", root.join(".tools"))
        .env("RASP_CACHE_DIR", root.join(".cache"));
    for key in CLEARED_ENV {
        _ = command.env_remove(key);
    }
    command.output().unwrap()
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn document(output: &Output) -> Value {
    serde_json::from_str(&stdout(output)).unwrap_or_else(|error| {
        panic!(
            "stdout is not one JSON document ({error}):\n{}\n{}",
            stdout(output),
            String::from_utf8_lossy(&output.stderr)
        )
    })
}

fn located(path: &str, line: u64, column: u64) -> (String, u64, u64) {
    (path.to_owned(), line, column)
}

fn assert_sorted(label: &str, places: &[(String, u64, u64)]) {
    assert!(places.len() >= 4, "{label}: too few findings: {places:?}");
    let mut sorted = places.to_vec();
    sorted.sort();
    assert_eq!(places, sorted.as_slice(), "{label}: findings not sorted");
}

fn assert_rasp_report(engine: &Engine, format: &str, output: &Output) {
    let label = format!("{} {format}", engine.prefix);
    let text = stdout(output);
    assert!(
        !text.contains(engine.native_rule) || text.contains(engine.prefix),
        "{label}: engine output instead of rasp's:\n{text}"
    );
    match format {
        "json" => {
            let value = document(output);
            for key in ["version", "root", "filesChecked", "summary", "failed"] {
                assert!(value.get(key).is_some(), "{label}: no `{key}` in {value}");
            }
            let diagnostics = value["diagnostics"].as_array().unwrap();
            let places: Vec<_> = diagnostics
                .iter()
                .map(|d| {
                    let rule = d["rule"].as_str().unwrap();
                    assert!(rule.starts_with(engine.prefix), "{label}: rule {rule}");
                    located(
                        d["path"].as_str().unwrap(),
                        d["line"].as_u64().unwrap(),
                        d["column"].as_u64().unwrap(),
                    )
                })
                .collect();
            assert_sorted(&label, &places);
        }
        "sarif" => {
            let value = document(output);
            let run = &value["runs"][0];
            assert_eq!(run["tool"]["driver"]["name"], "rasp", "{label}");
            let places: Vec<_> = run["results"]
                .as_array()
                .unwrap()
                .iter()
                .map(|result| {
                    let rule = result["ruleId"].as_str().unwrap();
                    assert!(rule.starts_with(engine.prefix), "{label}: rule {rule}");
                    let location = &result["locations"][0]["physicalLocation"];
                    located(
                        location["artifactLocation"]["uri"].as_str().unwrap(),
                        location["region"]["startLine"].as_u64().unwrap(),
                        location["region"]["startColumn"].as_u64().unwrap(),
                    )
                })
                .collect();
            assert_sorted(&label, &places);
        }
        "gitlab" => {
            let value = document(output);
            let places: Vec<_> = value
                .as_array()
                .unwrap()
                .iter()
                .map(|issue| {
                    let rule = issue["check_name"].as_str().unwrap();
                    assert!(rule.starts_with(engine.prefix), "{label}: rule {rule}");
                    located(
                        issue["location"]["path"].as_str().unwrap(),
                        issue["location"]["lines"]["begin"].as_u64().unwrap(),
                        0,
                    )
                })
                .collect();
            assert_sorted(&label, &places);
        }
        "junit" => {
            assert!(
                text.contains(r#"<testsuites name="rasp""#),
                "{label}: not rasp's junit:\n{text}"
            );
            assert!(text.contains(engine.prefix), "{label}:\n{text}");
        }
        "github" => {
            let annotations: Vec<&str> = text.lines().filter(|l| l.starts_with("::")).collect();
            assert!(annotations.len() >= 4, "{label}: annotations:\n{text}");
            assert!(
                annotations.iter().all(|line| line.contains(engine.prefix)),
                "{label}: annotations without rasp rule names:\n{text}"
            );
        }
        _ => {
            let places: Vec<_> = text
                .lines()
                .filter(|line| line.contains(": error [") || line.contains(": warning ["))
                .map(|line| {
                    let mut parts = line.splitn(4, ':');
                    let path = parts.next().unwrap();
                    let row = parts.next().unwrap().parse().unwrap();
                    let column = parts.next().unwrap().parse().unwrap();
                    let rest = parts.next().unwrap();
                    assert!(
                        rest.contains(&format!("[{}", engine.prefix)),
                        "{label}: {line}"
                    );
                    located(path, row, column)
                })
                .collect();
            assert_sorted(&label, &places);
        }
    }
}

fn every_schema_format_prints_rasps_report(engine: &Engine) {
    let dir = project(engine);
    for format in SCHEMA_FORMATS {
        let output = lint(dir.path(), &[engine.flag, format]);
        assert_rasp_report(engine, format, &output);
        let joined = format!("{}={format}", engine.flag);
        let output = lint(dir.path(), &[&joined]);
        assert_rasp_report(engine, format, &output);
    }
}

#[test]
fn oxlint_alone_prints_rasps_report_in_every_schema_format() {
    every_schema_format_prints_rasps_report(&OXLINT);
}

#[test]
fn ruff_alone_prints_rasps_report_in_every_schema_format() {
    every_schema_format_prints_rasps_report(&RUFF);
}

#[test]
fn the_other_spelling_of_the_format_flag_gives_the_same_report() {
    for (engine, other) in [(&OXLINT, "--output-format"), (&RUFF, "-f")] {
        let dir = project(engine);
        for format in SCHEMA_FORMATS {
            let output = lint(dir.path(), &[other, format]);
            assert_rasp_report(engine, format, &output);
        }
    }
}

#[test]
fn json_from_one_engine_is_the_same_on_every_run() {
    for engine in [&OXLINT, &RUFF] {
        let dir = project(engine);
        let runs: Vec<Value> = (0..3)
            .map(|_| {
                let mut value = document(&lint(dir.path(), &[engine.flag, "json"]));
                drop(value.as_object_mut().unwrap().remove("durationMs"));
                value
            })
            .collect();
        assert_eq!(runs[0], runs[1], "{}", engine.prefix);
        assert_eq!(runs[1], runs[2], "{}", engine.prefix);
    }
}

#[test]
fn one_engine_keeps_its_own_output_for_its_display_formats() {
    for (engine, formats) in [
        (&OXLINT, &["default", "stylish"][..]),
        (&RUFF, &["full", "grouped"][..]),
    ] {
        let dir = project(engine);
        for format in formats {
            let text = stdout(&lint(dir.path(), &[engine.flag, format]));
            assert!(
                text.contains(engine.native_rule) && !text.contains(engine.prefix),
                "{} {format}: expected the engine's own output:\n{text}",
                engine.prefix
            );
        }
    }
    let dir = project(&RUFF);
    let text = stdout(&lint(dir.path(), &["--output-format", "json-lines"]));
    let lines: Vec<Value> = text
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert!(lines.len() >= 4, "{text}");
    assert!(
        lines
            .iter()
            .all(|line| line["filename"].is_string() && line.get("rule").is_none()),
        "{text}"
    );
    assert!(lines.iter().any(|line| line["code"] == "F401"), "{text}");
}
