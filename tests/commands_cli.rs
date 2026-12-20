use std::path::Path;
use std::process::Command;

use serde_json::Value;

struct Run {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

impl Run {
    fn both(&self) -> String {
        format!("{}{}", self.stdout, self.stderr)
    }
}

fn rasp(dir: &Path, args: &[&str]) -> Run {
    let out = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(args)
        .current_dir(dir)
        .env("NO_COLOR", "1")
        .env("RASP_NO_CACHE", "1")
        .env_remove("GITHUB_ACTIONS")
        .env_remove("GITHUB_STEP_SUMMARY")
        .env_remove("RASP_CACHE_DIR")
        .output()
        .unwrap();
    Run {
        code: out.status.code(),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    }
}

fn project(files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (path, text) in files {
        write(dir.path(), path, text);
    }
    dir
}

fn write(dir: &Path, path: &str, text: &str) {
    let path = dir.join(path);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn read(dir: &Path, path: &str) -> String {
    std::fs::read_to_string(dir.join(path)).unwrap()
}

fn misspelled() -> String {
    [["t", "eh"].concat(), ["lang", "auge"].concat()].join(" ")
}

fn spelling_project() -> tempfile::TempDir {
    let dir = project(&[]);
    write(dir.path(), "s.md", &format!("{}\n", misspelled()));
    dir
}

#[test]
fn spell_fix_rewrites_files_but_not_ignored_ones() {
    let dir = spelling_project();
    let text = format!("{}\n", misspelled());
    write(dir.path(), "ignored/t.md", &text);
    write(dir.path(), ".raspignore", "ignored/\n");
    let found = rasp(dir.path(), &["spell", "--format", "compact"]);
    assert_eq!(found.code, Some(1), "{}", found.both());
    assert!(
        found.stdout.contains("s.md:1:1: error [typos]"),
        "{}",
        found.both()
    );
    assert!(
        found.stdout.contains("s.md:1:5: error [typos]"),
        "{}",
        found.both()
    );
    assert!(!found.stdout.contains("ignored/"), "{}", found.both());
    let fixed = rasp(dir.path(), &["spell", "--fix"]);
    assert_eq!(fixed.code, Some(0), "{}", fixed.both());
    assert!(
        fixed.stdout.contains("fixed 2 problems in 1 file"),
        "{}",
        fixed.both()
    );
    assert_eq!(read(dir.path(), "s.md"), "the language\n");
    assert_eq!(read(dir.path(), "ignored/t.md"), text);
}

#[test]
fn spell_writes_every_report_format() {
    let dir = spelling_project();
    let sarif = rasp(dir.path(), &["spell", "--format", "sarif"]);
    assert_eq!(sarif.code, Some(1), "{}", sarif.both());
    let sarif: Value = serde_json::from_str(&sarif.stdout).unwrap();
    let result = &sarif["runs"][0]["results"][0];
    assert_eq!(result["ruleId"], "typos");
    assert_eq!(
        result["locations"][0]["physicalLocation"]["artifactLocation"]["uri"],
        "s.md"
    );
    let github = rasp(dir.path(), &["spell", "--format", "github"]);
    assert_eq!(github.code, Some(1), "{}", github.both());
    assert!(
        github
            .stdout
            .lines()
            .next()
            .unwrap()
            .starts_with("::error file=s.md,line=1,col=1,endLine=1,endColumn=4,title=rasp typos::"),
        "{}",
        github.both()
    );
    let junit = rasp(dir.path(), &["spell", "--format", "junit"]);
    assert_eq!(junit.code, Some(1), "{}", junit.both());
    assert_eq!(
        junit.stdout.matches("<failure").count(),
        1,
        "{}",
        junit.stdout
    );
    assert!(
        junit
            .stdout
            .contains("<testcase classname=\"rasp\" name=\"s.md\" file=\"s.md\">"),
        "{}",
        junit.stdout
    );
    let gitlab = rasp(dir.path(), &["spell", "--format", "gitlab"]);
    assert_eq!(gitlab.code, Some(1), "{}", gitlab.both());
    let gitlab: Value = serde_json::from_str(&gitlab.stdout).unwrap();
    let issues = gitlab.as_array().unwrap();
    assert_eq!(issues.len(), 2, "{gitlab}");
    for issue in issues {
        assert_eq!(issue["check_name"], "typos", "{issue}");
        assert_eq!(issue["location"]["path"], "s.md", "{issue}");
        assert_eq!(issue["location"]["lines"]["begin"], 1, "{issue}");
    }
}

#[test]
fn env_check_writes_every_report_format() {
    let dir = project(&[
        (
            "rasp.toml",
            "[env]\nfiles = [\".env\"]\n\n[env.vars.PORT]\ntype = \"int\"\nrequired = true\n",
        ),
        (".env", "PORT=abc\n"),
    ]);
    let github = rasp(dir.path(), &["env", "check", "--format", "github"]);
    assert_eq!(github.code, Some(1), "{}", github.both());
    assert_eq!(
        github.stdout.lines().next(),
        Some(
            "::error file=.env,line=1,col=1,endLine=1,endColumn=5,title=rasp env-type::PORT must be an integer"
        ),
        "{}",
        github.both()
    );
    let junit = rasp(dir.path(), &["env", "check", "--format", "junit"]);
    assert_eq!(junit.code, Some(1), "{}", junit.both());
    assert!(
        junit
            .stdout
            .contains(".env:1:1: error [env-type] PORT must be an integer</failure>"),
        "{}",
        junit.stdout
    );
    let gitlab = rasp(dir.path(), &["env", "check", "--format", "gitlab"]);
    assert_eq!(gitlab.code, Some(1), "{}", gitlab.both());
    let gitlab: Value = serde_json::from_str(&gitlab.stdout).unwrap();
    assert_eq!(gitlab[0]["check_name"], "env-type", "{gitlab}");
    assert_eq!(gitlab[0]["location"]["path"], ".env", "{gitlab}");
    assert_eq!(gitlab[0]["severity"], "major", "{gitlab}");
    let sarif = rasp(dir.path(), &["env", "check", "--format", "sarif"]);
    assert_eq!(sarif.code, Some(1), "{}", sarif.both());
    let sarif: Value = serde_json::from_str(&sarif.stdout).unwrap();
    let result = &sarif["runs"][0]["results"][0];
    assert_eq!(result["ruleId"], "env-type", "{sarif}");
    assert_eq!(
        result["locations"][0]["physicalLocation"]["artifactLocation"]["uri"], ".env",
        "{sarif}"
    );
}

fn validate(dir: &Path, format: &str) -> Run {
    rasp(dir, &["schema", "validate", "x.json", "--format", format])
}

#[test]
fn schema_validate_writes_github_junit_and_gitlab() {
    let dir = project(&[
        (
            "s.json",
            "{\"type\":\"object\",\"properties\":{\"a\":{\"type\":\"integer\"}}}\n",
        ),
        ("x.json", "{\"$schema\":\"./s.json\",\"a\":\"x\"}\n"),
    ]);
    let github = validate(dir.path(), "github");
    assert_eq!(github.code, Some(1), "{}", github.both());
    assert!(
        github.stdout.lines().next().unwrap().starts_with(
            "::error file=x.json,line=1,col=1,endLine=1,endColumn=1,title=rasp schema::/a: "
        ),
        "{}",
        github.both()
    );
    let junit = validate(dir.path(), "junit");
    assert_eq!(junit.code, Some(1), "{}", junit.both());
    assert!(
        junit
            .stdout
            .contains("<testcase classname=\"rasp\" name=\"x.json\" file=\"x.json\">"),
        "{}",
        junit.stdout
    );
    assert_eq!(
        junit.stdout.matches("<failure").count(),
        1,
        "{}",
        junit.stdout
    );
    let gitlab = validate(dir.path(), "gitlab");
    assert_eq!(gitlab.code, Some(1), "{}", gitlab.both());
    let gitlab: Value = serde_json::from_str(&gitlab.stdout).unwrap();
    assert_eq!(gitlab[0]["check_name"], "schema", "{gitlab}");
    assert_eq!(gitlab[0]["location"]["path"], "x.json", "{gitlab}");
}

const FAILING_PIPELINE: &str = "[tasks.a]\nrun = \"exit 1\"\n\n[tasks.b]\nrun = \"echo b-ran\"\n\n[pipelines.p]\ntasks = [\"a\", \"b\"]\n";

#[test]
fn fail_fast_skips_tasks_that_have_not_started() {
    let dir = project(&[("rasp.toml", FAILING_PIPELINE)]);
    let fast = rasp(
        dir.path(),
        &["run", "p", "--no-cache", "--fail-fast", "--parallel", "1"],
    );
    assert_eq!(fast.code, Some(1), "{}", fast.both());
    assert!(
        fast.stdout.contains("b skipped after an earlier failure"),
        "{}",
        fast.both()
    );
    assert!(
        fast.stdout
            .contains("0 passed (0 cached), 1 failed, 1 skipped"),
        "{}",
        fast.both()
    );
    assert!(!fast.stdout.contains("b-ran"), "{}", fast.both());
    let all = rasp(
        dir.path(),
        &[
            "run",
            "p",
            "--no-cache",
            "--no-fail-fast",
            "--parallel",
            "1",
        ],
    );
    assert_eq!(all.code, Some(1), "{}", all.both());
    assert!(all.stdout.contains("b-ran"), "{}", all.both());
    assert!(
        all.stdout
            .contains("1 passed (0 cached), 1 failed, 0 skipped"),
        "{}",
        all.both()
    );
}

#[test]
fn run_and_plan_exit_two_on_bad_input() {
    let dir = project(&[("rasp.toml", FAILING_PIPELINE)]);
    let report = rasp(dir.path(), &["run", "p", "--report", "bogus=x"]);
    assert_eq!(report.code, Some(2), "{}", report.both());
    assert!(
        report.stderr.contains(
            "rasp: unknown report format `bogus`; use junit, sarif, gitlab, json or markdown"
        ),
        "{}",
        report.both()
    );
    let plan = rasp(dir.path(), &["plan", "nope"]);
    assert_eq!(plan.code, Some(2), "{}", plan.both());
    assert!(
        plan.stderr
            .starts_with("rasp: no task or pipeline named `nope`"),
        "{}",
        plan.both()
    );
}

fn split_project() -> tempfile::TempDir {
    project(&[(
        "messages/en.json",
        "{\"home\":{\"title\":\"Home\"},\"cart\":{\"empty\":\"Empty\",\"total\":\"Total\"}}\n",
    )])
}

fn files(dir: &Path) -> Vec<String> {
    let mut found: Vec<String> = walk(dir)
        .into_iter()
        .map(|path| {
            path.strip_prefix(dir)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/")
        })
        .collect();
    found.sort();
    found
}

fn walk(dir: &Path) -> Vec<std::path::PathBuf> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(walk(&path));
        } else {
            found.push(path);
        }
    }
    found
}

#[test]
fn i18n_split_dry_run_writes_nothing() {
    let dir = split_project();
    let before = files(dir.path());
    let run = rasp(
        dir.path(),
        &["i18n", "split", "messages/en.json", "--dry-run"],
    );
    assert_eq!(run.code, Some(0), "{}", run.both());
    assert!(
        run.stdout.contains("messages/en/cart.json  2 keys"),
        "{}",
        run.both()
    );
    assert!(
        run.stdout.contains("messages/en/home.json  1 key"),
        "{}",
        run.both()
    );
    assert!(
        run.both().contains("dry run, nothing written"),
        "{}",
        run.both()
    );
    assert_eq!(files(dir.path()), before);
}

#[test]
fn i18n_split_remove_deletes_the_source_and_merge_dry_run_writes_nothing() {
    let dir = split_project();
    let run = rasp(
        dir.path(),
        &["i18n", "split", "messages/en.json", "--remove"],
    );
    assert_eq!(run.code, Some(0), "{}", run.both());
    assert_eq!(
        files(dir.path()),
        [
            "messages/en/.rasp-split.json",
            "messages/en/cart.json",
            "messages/en/home.json"
        ]
    );
    let cart: Value = serde_json::from_str(&read(dir.path(), "messages/en/cart.json")).unwrap();
    assert_eq!(
        cart,
        serde_json::json!({"empty": "Empty", "total": "Total"})
    );
    let home: Value = serde_json::from_str(&read(dir.path(), "messages/en/home.json")).unwrap();
    assert_eq!(home, serde_json::json!({"title": "Home"}));
    let merged = rasp(dir.path(), &["i18n", "merge", "messages/en", "--dry-run"]);
    assert_eq!(merged.code, Some(0), "{}", merged.both());
    let printed: Value = serde_json::from_str(&merged.stdout).unwrap();
    assert_eq!(
        printed,
        serde_json::json!({"home": {"title": "Home"}, "cart": {"empty": "Empty", "total": "Total"}})
    );
    assert!(!dir.path().join("messages/en.json").exists());
}

fn python_deadcode() -> tempfile::TempDir {
    project(&[
        (
            "app.py",
            "def used():\n    return 1\n\n\ndef unused():\n    return 2\n\n\nprint(used())\n",
        ),
        (
            "pyproject.toml",
            "[project]\nname = \"x\"\nversion = \"0\"\n",
        ),
    ])
}

fn python_dead(dir: &Path, extra: &[&str]) -> Run {
    let mut args = vec!["deadcode", "--lang", "python", "--no-deps"];
    args.extend_from_slice(extra);
    rasp(dir, &args)
}

#[test]
fn deadcode_exit_code_flags() {
    let dir = python_deadcode();
    let found = python_dead(dir.path(), &[]);
    assert_eq!(found.code, Some(1), "{}", found.both());
    assert!(
        found
            .stdout
            .contains("app.py:5: unused function 'unused' (60% confidence)"),
        "{}",
        found.both()
    );
    let quiet = python_dead(dir.path(), &["--no-exit-code"]);
    assert_eq!(quiet.code, Some(0), "{}", quiet.both());
    assert!(
        quiet.stdout.contains("unused function 'unused'"),
        "{}",
        quiet.both()
    );
    let allowed = python_dead(dir.path(), &["--max-issues", "1"]);
    assert_eq!(allowed.code, Some(0), "{}", allowed.both());
    let strict = python_dead(dir.path(), &["--max-issues", "0"]);
    assert_eq!(strict.code, Some(1), "{}", strict.both());
    let whitelist = python_dead(dir.path(), &["--make-whitelist"]);
    assert_eq!(whitelist.code, Some(1), "{}", whitelist.both());
    assert!(
        whitelist
            .stdout
            .contains("unused  # unused function (app.py:5)"),
        "{}",
        whitelist.both()
    );
}

#[test]
fn deadcode_fix_type_limits_what_fix_changes() {
    let package = "{\"name\":\"x\",\"version\":\"0.0.0\",\"main\":\"index.js\",\"dependencies\":{\"left-pad\":\"1.0.0\"}}\n";
    let dir = project(&[
        ("package.json", package),
        (
            "index.js",
            "const { used } = require(\"./lib\");\nused();\n",
        ),
        (
            "lib.js",
            "export function used() {}\nexport function unused() {}\n",
        ),
        ("orphan.js", "export const orphan = 1;\n"),
    ]);
    let run = rasp(
        dir.path(),
        &["deadcode", "--lang", "js", "--fix", "--fix-type", "exports"],
    );
    assert_eq!(run.code, Some(0), "{}", run.both());
    assert!(
        run.both()
            .contains("removed 1 exports, 0 dependencies and 0 files"),
        "{}",
        run.both()
    );
    assert_eq!(
        read(dir.path(), "lib.js"),
        "export function used() {}\nfunction unused() {}\n"
    );
    assert_eq!(read(dir.path(), "package.json"), package);
    assert!(dir.path().join("orphan.js").exists());
}
