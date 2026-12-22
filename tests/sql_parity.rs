#![cfg(feature = "sql")]

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

fn official() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("RASP_PARITY_SQRUFF") {
        return Some(PathBuf::from(path));
    }
    assert!(
        std::env::var_os("CI").is_none(),
        "RASP_PARITY_SQRUFF must point at the official sqruff binary in CI"
    );
    None
}

const FILES: &[(&str, &str)] = &[
    (
        "queries/report.sql",
        "select a,b from t where x=1\nSELECT  c FROM   u\n",
    ),
    (
        "models/orders.sql",
        "SELECT o.id, sum(o.total) as Total\nfrom orders o JOIN customers c on o.customer_id = c.id\nwhere o.status='paid'   \ngroup by o.id\n",
    ),
    (
        "migrations/001_init.sql",
        "create table users (id int primary key,name varchar(50) NOT NULL);\ninsert into users values (1,'a'),(2,'b');\n",
    ),
];

type Key = (String, u64, u64, String);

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
        std::fs::write(root.join(".sqruff"), config).unwrap();
    }
    (dir, root)
}

fn rasp(root: &Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(args)
        .current_dir(root)
        .env_remove("GITHUB_ACTIONS")
        .output()
        .unwrap()
}

fn sqruff_findings(sqruff: &Path, root: &Path) -> BTreeSet<Key> {
    let output = Command::new(sqruff)
        .args(["lint", "--format", "json"])
        .args(FILES.iter().map(|(rel, _)| *rel))
        .current_dir(root)
        .output()
        .unwrap();
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let mut keys = BTreeSet::new();
    for (file, findings) in value.as_object().unwrap() {
        for f in findings.as_array().unwrap() {
            _ = keys.insert((
                file.replace('\\', "/"),
                f["range"]["start"]["line"].as_u64().unwrap(),
                f["range"]["start"]["character"].as_u64().unwrap(),
                format!("sqruff/{}", f["code"].as_str().unwrap()),
            ));
        }
    }
    keys
}

fn rasp_findings(root: &Path) -> BTreeSet<Key> {
    let output = rasp(root, &["lint", "--output-format", "json", "."]);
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
fn lint_matches_sqruff() {
    let Some(sqruff) = official() else {
        return;
    };
    let (_dir, root) = project(None);
    let want = sqruff_findings(&sqruff, &root);
    assert!(want.len() > 5, "the corpus triggers sqruff");
    assert_eq!(rasp_findings(&root), want);
}

#[test]
fn lint_matches_sqruff_with_config_and_rasp_rules() {
    let Some(sqruff) = official() else {
        return;
    };
    let (_dir, root) = project(Some(
        "[sqruff]\ndialect = postgres\nexclude_rules = LT01\n\n[sqruff:rules:capitalisation.keywords]\ncapitalisation_policy = upper\n",
    ));
    let want = sqruff_findings(&sqruff, &root);
    assert!(want.iter().all(|k| k.3 != "sqruff/LT01"), "config applies");
    assert_eq!(rasp_findings(&root), want);
    std::fs::write(
        root.join("rasp.toml"),
        "[rules]\n\"sqruff/CP01\" = \"off\"\n",
    )
    .unwrap();
    let filtered: BTreeSet<Key> = want.into_iter().filter(|k| k.3 != "sqruff/CP01").collect();
    assert_eq!(rasp_findings(&root), filtered);
}

fn check_fmt(config: &str) {
    let Some(sqruff) = official() else {
        return;
    };
    let rules = "[sqruff]\nrules = CP01,CP04,JJ01,LT01,LT02,LT05,LT06,LT07,LT08,LT10,LT11,LT12\n";
    let (_expected_dir, expected) = project(Some(&config.replacen("[sqruff]\n", rules, 1)));
    let output = Command::new(&sqruff)
        .args(["fix"])
        .args(FILES.iter().map(|(rel, _)| *rel))
        .current_dir(&expected)
        .output()
        .unwrap();
    assert!(
        output.status.code().is_some_and(|code| code <= 1),
        "sqruff fix ran"
    );
    let (_dir, root) = project(Some(config));
    let output = rasp(&root, &["fmt", "."]);
    assert!(
        output.status.success(),
        "rasp fmt failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let mut changed = 0;
    for (rel, original) in FILES {
        let got = std::fs::read_to_string(root.join(rel)).unwrap();
        changed += usize::from(got != *original);
        assert_eq!(
            got,
            std::fs::read_to_string(expected.join(rel)).unwrap(),
            "{rel} differs from sqruff fix"
        );
    }
    assert!(changed >= 2, "rasp fmt rewrote the parsable files");
    let output = rasp(&root, &["fmt", "--check", "."]);
    assert!(output.status.success(), "formatted SQL passes --check");
}

#[test]
fn fmt_matches_the_layout_rules_of_sqruff_fix() {
    check_fmt("[sqruff]\n");
}

#[test]
fn fmt_matches_the_layout_rules_of_sqruff_fix_with_config() {
    check_fmt(
        "[sqruff]\ndialect = postgres\n\n[sqruff:rules:capitalisation.keywords]\ncapitalisation_policy = lower\n",
    );
}

#[test]
fn lint_fix_matches_sqruff_fix() {
    let Some(sqruff) = official() else {
        return;
    };
    let (_expected_dir, expected) = project(None);
    _ = Command::new(&sqruff)
        .args(["fix"])
        .args(FILES.iter().map(|(rel, _)| *rel))
        .current_dir(&expected)
        .status()
        .unwrap();
    let (_dir, root) = project(None);
    drop(rasp(&root, &["lint", "--fix", "."]));
    for (rel, _) in FILES {
        assert_eq!(
            std::fs::read_to_string(root.join(rel)).unwrap(),
            std::fs::read_to_string(expected.join(rel)).unwrap(),
            "{rel} differs from sqruff fix"
        );
    }
}

fn cte_file(ctes: usize) -> String {
    let bodies: Vec<String> = (0..ctes)
        .map(|n| format!("c{n} as (\n    select {n} as x)"))
        .collect();
    format!("with {}\nselect * from c0\n", bodies.join(",\n"))
}

fn cte_brackets(findings: BTreeSet<Key>) -> Vec<(u64, u64)> {
    findings
        .into_iter()
        .filter(|(_, _, _, rule)| rule == "sqruff/LT07")
        .map(|(_, line, column, _)| (line, column))
        .collect()
}

#[test]
fn every_cte_bracket_after_code_is_reported_on_every_run() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    std::fs::create_dir_all(root.join(".git")).unwrap();
    std::fs::write(
        root.join("w.sql"),
        "with a as (\n    select 1 as x),\nb as (\n    select 2 as x\n),\nc as (select 3 as x),\nd as (\n    with e as (\n        select 4 as x)\n    select x from e)\nselect * from a, b, c, d\n",
    )
    .unwrap();
    for _ in 0..4 {
        assert_eq!(
            cte_brackets(rasp_findings(&root)),
            [(2, 18), (9, 22), (10, 20)]
        );
    }
}

#[test]
fn the_cte_brackets_sqruff_picks_are_among_the_reported_ones() {
    let Some(sqruff) = official() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    std::fs::create_dir_all(root.join(".git")).unwrap();
    std::fs::write(root.join("w.sql"), cte_file(6)).unwrap();
    let got = cte_brackets(rasp_findings(&root));
    assert_eq!(got.len(), 6);
    for _ in 0..4 {
        let output = Command::new(&sqruff)
            .args(["lint", "--format", "json", "w.sql"])
            .current_dir(&root)
            .output()
            .unwrap();
        let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        let picked: Vec<(u64, u64)> = value["w.sql"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|f| f["code"] == "LT07")
            .map(|f| {
                let start = &f["range"]["start"];
                (
                    start["line"].as_u64().unwrap(),
                    start["character"].as_u64().unwrap(),
                )
            })
            .collect();
        assert_eq!(picked.len(), 1);
        assert!(got.contains(&picked[0]), "{picked:?} is not in {got:?}");
    }
}

#[test]
fn fmt_moves_every_cte_bracket_in_one_run() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    std::fs::create_dir_all(root.join(".git")).unwrap();
    std::fs::write(root.join("w.sql"), cte_file(25)).unwrap();
    let output = rasp(&root, &["fmt", "."]);
    assert!(output.status.success());
    let text = std::fs::read_to_string(root.join("w.sql")).unwrap();
    assert_eq!(
        text.lines().filter(|line| line.starts_with(')')).count(),
        25
    );
    assert!(rasp(&root, &["fmt", "--check", "."]).status.success());
}

#[test]
fn fmt_changes_no_names_and_no_operators() {
    let (_dir, root) = project(None);
    for (config, source, expected) in [
        (
            None,
            "SELECT a   FROM t UNION SELECT B FROM u;\n",
            "SELECT a FROM t\nUNION\nSELECT B FROM u;\n",
        ),
        (
            None,
            "SELECT Total,   NAME2, a b FROM orders o;\n",
            "SELECT Total, NAME2, a b FROM orders o;\n",
        ),
        (
            None,
            "SELECT toDate(x),   COUNT(*) from t\n",
            "SELECT toDate(x), COUNT(*) FROM t\n",
        ),
        (
            Some("[sqruff]\nrules = AL05,LT01\n"),
            "SELECT a   FROM t x;\n",
            "SELECT a FROM t x;\n",
        ),
        (
            Some("[sqruff]\nexclude_rules = LT01\n"),
            "SELECT a   FROM t x;\n",
            "SELECT a   FROM t x;\n",
        ),
    ] {
        let path = root.join("queries/q.sql");
        std::fs::write(&path, source).unwrap();
        match config {
            Some(config) => std::fs::write(root.join("queries/.sqruff"), config).unwrap(),
            None => drop(std::fs::remove_file(root.join("queries/.sqruff"))),
        }
        let output = rasp(&root, &["fmt", "--no-cache", "queries/q.sql"]);
        assert!(output.status.success(), "{source}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), expected);
    }
}
