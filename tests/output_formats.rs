use std::path::Path;
use std::process::Command;
use std::sync::LazyLock;

use regex::Regex;

static TIME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\d+(?:\.\d+)?(?:ns|µs|ms|s)\b").unwrap());
static COMPACT_FINDING: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?P<path>[^:]+):(?P<line>\d+):(?P<column>\d+): (?P<level>error|warning) \[(?P<rule>[^\]]+)\] (?P<message>.+)$").unwrap()
});
static COMPACT_COUNT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?P<errors>\d+) errors?, (?P<warnings>\d+) warnings?, \d+ files?, <t>$").unwrap()
});
static CHECKED: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^Checked \d+ files? in <t>$").unwrap());

struct Run {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

impl Run {
    fn lines(&self) -> Vec<String> {
        TIME.replace_all(&self.stdout, "<t>")
            .lines()
            .map(str::to_owned)
            .collect()
    }
}

fn rasp(dir: &Path, args: &[&str]) -> Run {
    let out = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(args)
        .current_dir(dir)
        .env("NO_COLOR", "1")
        .env("RASP_NO_CACHE", "1")
        .env("GIT_CEILING_DIRECTORIES", dir.parent().unwrap())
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
    let status = Command::new("git")
        .args(["init", "-q"])
        .current_dir(dir.path())
        .env_remove("GIT_DIR")
        .env_remove("GIT_INDEX_FILE")
        .status()
        .unwrap();
    assert!(status.success());
    for (path, text) in files {
        let path = dir.path().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    dir
}

fn typo() -> String {
    ["t", "eh"].concat()
}

fn shop() -> tempfile::TempDir {
    let dir = project(&[
        (
            "config/app.schema.json",
            "{\"type\":\"object\",\"properties\":{\"port\":{\"type\":\"integer\"},\"name\":{\"type\":\"string\"}}}\n",
        ),
        (
            "config/app.json",
            "{\n  \"$schema\": \"./app.schema.json\",\n  \"port\": \"eighty\",\n  \"name\": 7\n}\n",
        ),
        (
            "config/ok.json",
            "{\n  \"$schema\": \"./app.schema.json\",\n  \"port\": 80\n}\n",
        ),
        (
            "rasp.toml",
            "[env]\nfiles = [\".env\"]\n\n[env.vars.PORT]\ntype = \"int\"\nrequired = true\n",
        ),
        (".env", "PORT=abc\nDEBUG=1\n"),
        (
            "messages/en.json",
            "{\"Home\":{\"title\":\"Hi\",\"cta\":\"Go\"}}\n",
        ),
        (
            "messages/fr.json",
            "{\"Home\":{\"title\":\"Salut\",\"stale\":\"Old\"}}\n",
        ),
        (
            "src/p.tsx",
            "import { useTranslations } from 'next-intl';\nexport function P() { const t = useTranslations('Home'); return t('title') + t('cta'); }\n",
        ),
        ("notes.txt", "ship it   \n"),
    ]);
    std::fs::write(dir.path().join("words.md"), format!("{} order\n", typo())).unwrap();
    dir
}

struct Finding {
    path: String,
    position: String,
    error: bool,
    rule: String,
    message: String,
}

fn compact_findings(run: &Run) -> Vec<Finding> {
    let lines = run.lines();
    let (count, findings) = lines.split_last().expect("a count line");
    let count = COMPACT_COUNT
        .captures(count)
        .unwrap_or_else(|| panic!("count line {count:?}\n{}", run.stdout));
    let findings: Vec<Finding> = findings
        .iter()
        .map(|line| {
            let found = COMPACT_FINDING
                .captures(line)
                .unwrap_or_else(|| panic!("finding line {line:?}\n{}", run.stdout));
            Finding {
                path: found["path"].to_owned(),
                position: format!("{}:{}", &found["line"], &found["column"]),
                error: &found["level"] == "error",
                rule: found["rule"].to_owned(),
                message: found["message"].to_owned(),
            }
        })
        .collect();
    let errors = findings.iter().filter(|f| f.error).count();
    assert_eq!(
        count["errors"].parse::<usize>().unwrap(),
        errors,
        "{}",
        run.stdout
    );
    assert_eq!(
        count["warnings"].parse::<usize>().unwrap(),
        findings.len() - errors,
        "{}",
        run.stdout
    );
    findings
}

fn summary_of(findings: &[Finding]) -> String {
    let errors = findings.iter().filter(|f| f.error).count();
    let warnings = findings.len() - errors;
    if findings.is_empty() {
        return "✓ no problems".to_owned();
    }
    let mut files: Vec<&str> = findings.iter().map(|f| f.path.as_str()).collect();
    files.dedup();
    let plural = |count: usize, word: &str| {
        if count == 1 {
            format!("{count} {word}")
        } else {
            format!("{count} {word}s")
        }
    };
    format!(
        "{} {} and {} in {}",
        if errors > 0 { "✗" } else { "!" },
        plural(errors, "error"),
        plural(warnings, "warning"),
        plural(files.len(), "file")
    )
}

fn pretty_block(findings: &[Finding]) -> Vec<String> {
    let mut block = Vec::new();
    for (index, finding) in findings.iter().enumerate() {
        if index == 0 || findings[index - 1].path != finding.path {
            if index > 0 {
                block.push(String::new());
            }
            block.push(finding.path.clone());
        }
        block.push(format!(
            "  {:>8}  {}  {}  {}",
            finding.position,
            if finding.error { "error" } else { "warn " },
            finding.message,
            finding.rule
        ));
    }
    block
}

fn without_excerpts(lines: &[String]) -> Vec<String> {
    lines
        .iter()
        .filter(|line| !line.trim_start().starts_with('│'))
        .cloned()
        .collect()
}

fn agrees_across_formats(dir: &Path, args: &[&str], expected: &[&str], code: i32) {
    let with = |extra: &[&str]| {
        let mut all = args.to_vec();
        all.extend_from_slice(extra);
        let run = rasp(dir, &all);
        assert_eq!(
            run.code,
            Some(code),
            "{all:?}\n{}{}",
            run.stdout,
            run.stderr
        );
        run
    };
    let compact = with(&["--format", "compact"]);
    let lines = compact.lines();
    assert_eq!(
        &lines[..lines.len() - 1],
        expected,
        "{args:?} compact\n{}",
        compact.stdout
    );
    let findings = compact_findings(&compact);

    let pretty = with(&["--format", "pretty"]);
    let shown = without_excerpts(&pretty.lines());
    let block = pretty_block(&findings);
    assert_eq!(
        shown[..block.len()],
        block[..],
        "{args:?} pretty\n{}",
        pretty.stdout
    );
    let summary = summary_of(&findings);
    let rest = &shown[block.len()..];
    let at = rest
        .iter()
        .position(|line| *line == summary)
        .unwrap_or_else(|| panic!("{args:?}: no {summary:?} in\n{}", pretty.stdout));
    assert!(
        rest[..at].iter().all(|line| line.is_empty()
            || line.contains("  source ")
            || line.ends_with(" translated")),
        "{args:?}: only blank lines or the locale table sit between the findings and the summary\n{}",
        pretty.stdout
    );
    assert!(
        CHECKED.is_match(&rest[at + 1]),
        "{args:?}\n{}",
        pretty.stdout
    );
    assert_eq!(
        pretty.lines(),
        with(&[]).lines(),
        "{args:?}: pretty is the default"
    );

    let quiet = with(&["--quiet"]);
    assert_eq!(
        quiet.lines(),
        rest[at..=at].to_vec(),
        "{args:?} --quiet\n{}",
        quiet.stdout
    );
    assert_eq!(
        with(&["-q", "--format", "compact"]).lines(),
        quiet.lines(),
        "{args:?}: --quiet shortens compact the same way"
    );

    let json = |extra: &[&str]| -> serde_json::Value {
        let run = with(extra);
        serde_json::from_str(&run.stdout)
            .unwrap_or_else(|error| panic!("{args:?} {extra:?}: {error}\n{}", run.stdout))
    };
    let full = json(&["--format", "json"]);
    let quiet_json = json(&["--format", "json", "--quiet"]);
    assert_eq!(
        quiet_json["diagnostics"], full["diagnostics"],
        "{args:?}: --quiet leaves json alone"
    );
    assert_eq!(quiet_json["summary"], full["summary"], "{args:?}");

    let annotations = |run: &Run| -> Vec<String> {
        run.lines()
            .into_iter()
            .filter(|line| line.starts_with("::"))
            .collect()
    };
    let github = with(&["--format", "github"]);
    let quiet_github = with(&["--format", "github", "--quiet"]);
    assert_eq!(
        annotations(&quiet_github),
        annotations(&github),
        "{args:?}: --quiet keeps the annotations\n{}",
        quiet_github.stdout
    );
    assert_eq!(annotations(&github).len(), findings.len(), "{args:?}");
    assert_eq!(
        quiet_github.lines().last(),
        Some(&summary),
        "{args:?}\n{}",
        quiet_github.stdout
    );
}

#[test]
fn schema_validate_prints_the_same_findings_in_pretty_compact_and_quiet() {
    let dir = shop();
    agrees_across_formats(
        dir.path(),
        &["schema", "validate", "config/app.json"],
        &[
            "config/app.json:3:1: error [schema] /port: *** is not of type \"integer\" (./app.schema.json)",
            "config/app.json:4:1: error [schema] /name: *** is not of type \"string\" (./app.schema.json)",
        ],
        1,
    );
    agrees_across_formats(
        dir.path(),
        &["schema", "validate", "config/ok.json"],
        &[],
        0,
    );
}

#[test]
fn env_check_prints_the_same_findings_in_pretty_compact_and_quiet() {
    let dir = shop();
    agrees_across_formats(
        dir.path(),
        &["env", "check"],
        &[
            ".env:1:1: error [env-type] PORT must be an integer",
            ".env:2:1: warning [env-unknown] DEBUG is not declared in the env schema",
        ],
        1,
    );
}

#[test]
fn i18n_check_prints_findings_in_position_order_in_every_format() {
    let dir = shop();
    agrees_across_formats(
        dir.path(),
        &["i18n", "check"],
        &[
            "messages/fr.json:1:1: error [i18n/missing-key] fr is missing `Home.cta` (en: \"Go\")",
            "messages/fr.json:1:27: warning [i18n/extra-key] `Home.stale` is not in the source locale en",
        ],
        1,
    );
    let pretty = rasp(dir.path(), &["i18n", "check"]);
    assert!(
        pretty.stdout.contains("fr           50.0%  1/2 translated"),
        "pretty shows the locale table before the summary\n{}",
        pretty.stdout
    );
    let quiet = rasp(dir.path(), &["i18n", "check", "--quiet"]);
    assert!(!quiet.stdout.contains("translated"), "{}", quiet.stdout);
}

#[test]
fn check_and_spell_quiet_print_only_the_problem_count() {
    let dir = shop();
    for args in [vec!["check", "notes.txt"], vec!["spell", "words.md"]] {
        let full = rasp(dir.path(), &args);
        let mut quiet_args = args.clone();
        quiet_args.push("--quiet");
        let quiet = rasp(dir.path(), &quiet_args);
        assert_eq!(quiet.code, full.code, "{args:?}\n{}", quiet.stdout);
        let lines = quiet.lines();
        assert_eq!(lines.len(), 1, "{args:?}\n{}", quiet.stdout);
        assert!(
            lines[0].starts_with("✗ ") || lines[0].starts_with("! "),
            "{args:?}\n{}",
            quiet.stdout
        );
        let full_lines = full.lines();
        assert!(
            CHECKED.is_match(full_lines.last().unwrap()),
            "{args:?}\n{}",
            full.stdout
        );
        assert_eq!(
            full_lines[full_lines.len() - 2],
            lines[0],
            "{args:?}: the full output ends with the same count, then the timing line\n{}",
            full.stdout
        );
        assert!(
            full_lines.len() > lines.len() + 1,
            "{args:?}\n{}",
            full.stdout
        );
        assert!(
            !quiet.stdout.contains(args[1]),
            "{args:?}: no file header or finding\n{}",
            quiet.stdout
        );
    }
}

#[test]
fn run_quiet_keeps_one_line_per_task_and_drops_the_logs() {
    let dir = project(&[(
        "rasp.toml",
        "[tasks.greet]\nrun = \"echo hello-from-greet\"\n\n[tasks.broken]\nrun = \"echo about-to-fail && exit 3\"\n\n[tasks.later]\nrun = \"echo later\"\ndeps = [\"broken\"]\n\n[pipelines.all]\ntasks = [\"greet\", \"broken\", \"later\"]\nfail_fast = false\n",
    )]);
    let full = rasp(dir.path(), &["run", "all"]);
    let quiet = rasp(dir.path(), &["run", "all", "--quiet"]);
    assert_eq!(full.code, Some(1), "{}{}", full.stdout, full.stderr);
    assert_eq!(quiet.code, Some(1), "{}{}", quiet.stdout, quiet.stderr);
    assert!(
        full.stdout.contains("  hello-from-greet"),
        "{}",
        full.stdout
    );
    assert!(full.stdout.contains("  about-to-fail"), "{}", full.stdout);
    for log in ["hello-from-greet", "about-to-fail"] {
        assert!(!quiet.stdout.contains(log), "{log}\n{}", quiet.stdout);
    }
    let mut task_lines: Vec<String> = quiet
        .lines()
        .into_iter()
        .filter(|line| !line.starts_with("rasp run") && !line.contains("pipeline all"))
        .collect();
    task_lines.sort();
    assert_eq!(
        task_lines,
        [
            "- later skipped, broken did not pass",
            "✓ greet <t>",
            "✗ broken failed, exit 3, <t>",
        ],
        "{}",
        quiet.stdout
    );
    let summary = |run: &Run| run.lines().last().cloned().unwrap();
    assert_eq!(summary(&quiet), summary(&full));
    assert_eq!(
        summary(&quiet),
        "✗ pipeline all: 1 passed (0 cached), 1 failed, 1 skipped in <t>"
    );
}
