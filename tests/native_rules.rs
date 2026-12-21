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
        let path = dir.path().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    dir
}

fn compact(dir: &Path, args: &[&str]) -> Run {
    let mut all = vec!["check", "--format", "compact"];
    all.extend_from_slice(args);
    rasp(dir, &all)
}

const STRICT: &str = "preset = \"strict\"\n\n[rules]\nno-comments = \"off\"\nmax-lines = { level = \"error\", max = 3 }\n";

#[test]
fn native_rules_report_their_findings_end_to_end() {
    let dir = project(&[
        ("rasp.toml", STRICT),
        ("c.txt", "<<<<<<< HEAD\na\n=======\nb\n>>>>>>> x\n"),
        ("bad.toml", "a = [\n"),
        ("d.js", "console.log(1);\n// TODO later\n"),
    ]);
    let run = compact(dir.path(), &[]);
    assert_eq!(run.code, Some(1), "{}", run.both());
    for line in [
        "bad.toml:1:6: error [toml-syntax] invalid TOML: unclosed array, expected `]`",
        "c.txt:1:1: error [conflict-markers] merge conflict marker",
        "c.txt:5:1: error [conflict-markers] merge conflict marker",
        "c.txt:1:1: error [max-lines] 5 lines, budget is 3",
        "d.js:1:1: error [debug-leftovers] debug leftover `console.log(`",
        "d.js:2:1: warning [todo-comments] TODO marker",
        "rasp.toml:1:1: error [max-lines] 5 lines, budget is 3",
    ] {
        assert!(
            run.stdout.lines().any(|printed| printed == line),
            "missing {line}\n{}",
            run.both()
        );
    }
}

#[test]
fn no_comments_skips_license_blocks_and_directives() {
    let dir = project(&[
        ("rasp.toml", "[rules]\nno-comments = \"error\"\n"),
        (
            "c.ts",
            "/*! MIT License */\n// eslint-disable-next-line no-console\nconsole.info(1);\n// plain comment\nconst a = 1;\n",
        ),
    ]);
    let run = compact(dir.path(), &["c.ts"]);
    assert_eq!(run.code, Some(1), "{}", run.both());
    let findings: Vec<&str> = run
        .stdout
        .lines()
        .filter(|line| line.contains("[no-comments]"))
        .collect();
    assert_eq!(
        findings,
        ["c.ts:4:1: error [no-comments] comment found: // plain comment"],
        "{}",
        run.both()
    );
}

#[test]
fn lockfile_conflict_is_reported_on_package_json_when_it_exists() {
    let dir = project(&[
        ("web/package.json", "{\"name\":\"web\"}\n"),
        ("web/package-lock.json", "{}\n"),
        ("web/yarn.lock", "\n"),
    ]);
    let run = compact(dir.path(), &[]);
    assert_eq!(run.code, Some(1), "{}", run.both());
    assert!(
        run.stdout.contains(
            "web/package.json:1:1: error [lockfile-conflict] lockfiles from 2 package managers: npm, yarn"
        ),
        "{}",
        run.both()
    );
}

#[test]
fn lockfile_conflict_without_package_json_points_at_a_lockfile() {
    let dir = project(&[("package-lock.json", "{}\n"), ("yarn.lock", "\n")]);
    let run = compact(dir.path(), &[]);
    assert_eq!(run.code, Some(1), "{}", run.both());
    assert!(
        run.stdout.contains(
            "package-lock.json:1:1: error [lockfile-conflict] lockfiles from 2 package managers: npm, yarn"
        ),
        "{}",
        run.both()
    );
    assert!(!run.stdout.contains("package.json:"), "{}", run.both());
}

#[test]
fn rasp_ignore_silences_a_secret_on_its_line() {
    let token = ["ghp_", "k3J9xQ2mR7vT4wZ8pL1nB6cY5dF0hG2sA9eU"].concat();
    let dir = project(&[]);
    std::fs::write(
        dir.path().join("k.ts"),
        format!("const token = \"{token}\";\n"),
    )
    .unwrap();
    let found = compact(dir.path(), &["k.ts"]);
    assert_eq!(found.code, Some(1), "{}", found.both());
    assert!(
        found.stdout.contains("k.ts:1:16: error [secrets]"),
        "{}",
        found.both()
    );
    std::fs::write(
        dir.path().join("k.ts"),
        format!("const token = \"{token}\"; // rasp-ignore secrets\n"),
    )
    .unwrap();
    let ignored = compact(dir.path(), &["k.ts"]);
    assert_eq!(ignored.code, Some(0), "{}", ignored.both());
    assert!(!ignored.stdout.contains("[secrets]"), "{}", ignored.both());
}

#[test]
fn rules_json_lists_every_rule_and_explain_knows_each_one() {
    let dir = project(&[]);
    let run = rasp(dir.path(), &["rules", "--json"]);
    assert_eq!(run.code, Some(0), "{}", run.both());
    let rules: Value = serde_json::from_str(&run.stdout).unwrap();
    let rules = rules.as_array().unwrap();
    assert_eq!(rules.len(), 16, "{}", run.stdout);
    for rule in rules {
        for key in ["id", "summary", "recommended", "strict", "fixable"] {
            assert!(rule.get(key).is_some(), "{key} missing in {rule}");
        }
    }
    let find = |id: &str| rules.iter().find(|rule| rule["id"] == id).unwrap();
    let em_dash = find("no-em-dash");
    assert_eq!(em_dash["recommended"], "warn");
    assert_eq!(em_dash["strict"], "error");
    assert_eq!(em_dash["fixable"], true);
    assert_eq!(find("no-comments")["recommended"], "off");
    let text = rasp(dir.path(), &["rules"]);
    assert_eq!(text.code, Some(0), "{}", text.both());
    for rule in rules {
        let id = rule["id"].as_str().unwrap();
        assert!(
            text.stdout.lines().any(|line| line.starts_with(id)),
            "{id} missing from rasp rules\n{}",
            text.stdout
        );
        let explained = rasp(dir.path(), &["explain", id]);
        assert_eq!(explained.code, Some(0), "{id}: {}", explained.both());
        assert!(explained.stdout.contains(id), "{id}: {}", explained.both());
    }
}

#[test]
fn schema_validate_names_a_misspelled_rule_id() {
    let dir = project(&[("rasp.toml", "[rules]\nmax-line = \"error\"\n")]);
    let run = rasp(
        dir.path(),
        &["schema", "validate", "rasp.toml", "--format", "compact"],
    );
    assert_eq!(run.code, Some(1), "{}", run.both());
    assert!(
        run.stdout.contains(
            "rasp.toml:2:1: error [schema] /rules/max-line: unknown rule `max-line` in [rules] (did you mean `max-lines`?)"
        ),
        "{}",
        run.both()
    );
}

#[test]
fn schema_validate_names_a_misspelled_rule_id_in_overrides() {
    let dir = project(&[(
        "rasp.toml",
        "[[overrides]]\nfiles = [\"tests/**\"]\nrules = { todo-comment = \"off\" }\n",
    )]);
    let run = rasp(
        dir.path(),
        &["schema", "validate", "rasp.toml", "--format", "compact"],
    );
    assert_eq!(run.code, Some(1), "{}", run.both());
    assert!(
        run.stdout.contains(
            "/overrides/0/rules/todo-comment: unknown rule `todo-comment` in [[overrides]] rules"
        ),
        "{}",
        run.both()
    );
}

#[test]
fn schema_validate_accepts_custom_engine_and_native_rule_ids() {
    let dir = project(&[(
        "rasp.toml",
        "[rules]\nmax-lines = \"warn\"\nshellcheck = \"off\"\n\"shellcheck/SC2086\" = \"warn\"\ntypos = \"warn\"\nlodash = \"warn\"\n\n[[custom]]\nid = \"lodash\"\npattern = \"lodash\"\nmessage = \"no lodash\"\n",
    )]);
    let run = rasp(dir.path(), &["schema", "validate", "rasp.toml"]);
    assert_eq!(run.code, Some(0), "{}", run.both());
    let check = rasp(dir.path(), &["check", "-q"]);
    assert_eq!(check.code, Some(0), "{}", check.both());
}

#[test]
fn schema_validate_offline_fails_when_the_catalog_is_not_cached() {
    let dir = project(&[
        ("rasp.toml", "[schema]\ncatalog = true\n"),
        ("package.json", "{\"name\":\"x\"}\n"),
    ]);
    let run = rasp(dir.path(), &["schema", "validate", "--offline"]);
    assert_eq!(run.code, Some(2), "{}", run.both());
    assert!(
        run.stderr.contains(
            "rasp: https://www.schemastore.org/api/json/catalog.json is not cached and --offline is set"
        ),
        "{}",
        run.both()
    );
}

#[test]
fn schema_validate_offline_reports_an_uncached_schema_reference() {
    let dir = project(&[(
        "x.json",
        "{\"$schema\":\"https://example.invalid/s.json\",\"a\":1}\n",
    )]);
    let run = rasp(
        dir.path(),
        &[
            "schema",
            "validate",
            "x.json",
            "--offline",
            "--format",
            "compact",
        ],
    );
    assert_eq!(run.code, Some(1), "{}", run.both());
    assert!(
        run.stdout.contains("is not cached and --offline is set"),
        "{}",
        run.both()
    );
    assert!(run.stdout.contains("[schema-load]"), "{}", run.both());
}

#[test]
fn schema_validate_deny_warnings_fails_on_a_file_without_a_schema() {
    let dir = project(&[("plain.yaml", "a: 1\n")]);
    let plain = rasp(
        dir.path(),
        &["schema", "validate", "plain.yaml", "--format", "compact"],
    );
    assert_eq!(plain.code, Some(0), "{}", plain.both());
    assert!(
        plain
            .stdout
            .contains("plain.yaml:1:1: warning [schema-missing] No schema applies to this file"),
        "{}",
        plain.both()
    );
    let denied = rasp(
        dir.path(),
        &["schema", "validate", "plain.yaml", "--deny-warnings", "-q"],
    );
    assert_eq!(denied.code, Some(1), "{}", denied.both());
}

#[test]
fn override_options_apply_to_the_files_they_match() {
    let rust = "pub const A: u8 = 1;\n".repeat(600);
    let script = "export const a = 1;\n".repeat(600);
    let dir = project(&[
        (
            "rasp.toml",
            "[rules]\nmax-lines = { level = \"warn\", max = 800 }\n\n[[overrides]]\nfiles = [\"**/*.rs\"]\nrules = { max-lines = { level = \"error\", max = 500 } }\n",
        ),
        ("src/lib.rs", &rust),
        ("src/app.ts", &script),
    ]);
    let run = rasp(dir.path(), &["check", "--format", "compact"]);
    assert_eq!(run.code, Some(1), "{}", run.both());
    assert!(
        run.stdout
            .contains("src/lib.rs:1:1: error [max-lines] 600 lines, budget is 500"),
        "{}",
        run.both()
    );
    assert!(!run.stdout.contains("src/app.ts"), "{}", run.both());
}

#[test]
fn comment_rules_read_markup_and_script_blocks_but_skip_literals() {
    let dir = project(&[
        ("rasp.toml", "[rules]\ntodo-comments = \"error\"\n"),
        (
            "a.vue",
            "<template>\n  <!-- TODO markup -->\n  <p>hi</p>\n</template>\n<script setup lang=\"ts\">\nconst re = /\\/\\/ TODO not a comment/;\n// TODO script\nconst s = \"// TODO in string\";\n</script>\n",
        ),
        (
            "b.js",
            "const re = /[/]\\/ TODO x/g; // FIXME real\nconst t = `// TODO tpl`;\n",
        ),
    ]);
    let run = compact(dir.path(), &["a.vue", "b.js"]);
    assert_eq!(run.code, Some(1), "{}", run.both());
    let mut findings: Vec<&str> = run
        .stdout
        .lines()
        .filter(|line| line.contains("[todo-comments]"))
        .collect();
    findings.sort_unstable();
    assert_eq!(
        findings,
        [
            "a.vue:2:3: error [todo-comments] TODO marker",
            "a.vue:7:1: error [todo-comments] TODO marker",
            "b.js:1:29: error [todo-comments] FIXME marker",
        ],
        "{}",
        run.both()
    );
}
