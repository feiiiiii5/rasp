use std::path::Path;
use std::process::Command;

use serde_json::{Value, json};

struct Run {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

impl Run {
    fn both(&self) -> String {
        format!("{}{}", self.stdout, self.stderr)
    }

    fn has_line(&self, expected: &str) -> bool {
        self.stdout.lines().any(|printed| printed == expected)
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
    std::fs::create_dir_all(dir.path().join(".git")).unwrap();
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

fn json_file(dir: &Path, path: &str) -> Value {
    serde_json::from_str(&read(dir, path)).unwrap()
}

#[test]
fn schema_validate_config_reads_that_file_and_roots_at_its_directory() {
    let dir = project(&[
        (
            "app/rasp.toml",
            "[[schema.mappings]]\nfiles = [\"*.cfg.json\"]\nschema = \"s.json\"\n",
        ),
        (
            "app/s.json",
            "{\"type\":\"object\",\"properties\":{\"a\":{\"type\":\"integer\"}}}\n",
        ),
        ("app/x.cfg.json", "{\"a\":\"x\"}\n"),
    ]);
    let run = rasp(
        dir.path(),
        &[
            "schema",
            "validate",
            "--config",
            "app/rasp.toml",
            "--format",
            "compact",
        ],
    );
    assert_eq!(run.code, Some(1), "{}", run.both());
    assert!(
        run.stdout.lines().any(|line| {
            line.starts_with("x.cfg.json:1:1: error [schema] /a: ") && line.ends_with("(s.json)")
        }),
        "{}",
        run.both()
    );
    let without = rasp(
        dir.path(),
        &[
            "schema",
            "validate",
            "app/x.cfg.json",
            "--format",
            "compact",
        ],
    );
    assert_eq!(without.code, Some(0), "{}", without.both());
    assert!(
        without.stdout.contains("[schema-missing]"),
        "{}",
        without.both()
    );
}

#[test]
fn env_check_config_reads_the_env_files_under_its_directory() {
    let dir = project(&[
        (
            "app/rasp.toml",
            "[env]\nfiles = [\".env\"]\n\n[env.vars.PORT]\ntype = \"int\"\nrequired = true\n",
        ),
        ("app/.env", "PORT=abc\n"),
        (".env", "PORT=8080\n"),
    ]);
    let run = rasp(
        dir.path(),
        &[
            "env",
            "check",
            "--config",
            "app/rasp.toml",
            "--format",
            "compact",
        ],
    );
    assert_eq!(run.code, Some(1), "{}", run.both());
    assert!(
        run.has_line(".env:1:1: error [env-type] PORT must be an integer"),
        "{}",
        run.both()
    );
}

const I18N_CONFIG: &str = "[i18n]\nsource = \"en\"\npaths = [\"text/app.{locale}.json\"]\n\n[i18n.rules]\nmissing-key = \"warn\"\n\n[i18n.extract]\nfunction = \"tr\"\n\n[i18n.translate]\ninstructions = \"Use informal tone.\"\n";

fn i18n_project() -> tempfile::TempDir {
    project(&[
        ("ui/rasp.toml", I18N_CONFIG),
        (
            "ui/text/app.en.json",
            "{\"a\":{\"x\":\"X\"},\"b\":{\"y\":\"Y\"}}\n",
        ),
        ("ui/text/app.fr.json", "{\"a\":{\"x\":\"X\"}}\n"),
    ])
}

#[test]
fn i18n_check_config_applies_its_rule_levels() {
    let dir = i18n_project();
    let run = rasp(
        dir.path(),
        &[
            "i18n",
            "check",
            "--config",
            "ui/rasp.toml",
            "--format",
            "compact",
        ],
    );
    assert_eq!(run.code, Some(0), "{}", run.both());
    assert!(
        run.has_line(
            "text/app.fr.json:1:1: warning [i18n/missing-key] fr is missing `b.y` (en: \"Y\")"
        ),
        "{}",
        run.both()
    );
    let without = rasp(dir.path(), &["i18n", "check", "--format", "compact"]);
    assert_eq!(without.code, Some(1), "{}", without.both());
    assert!(
        without.has_line(
            "ui/text/app.fr.json:1:1: error [i18n/missing-key] fr is missing `b.y` (en: \"Y\")"
        ),
        "{}",
        without.both()
    );
}

#[test]
fn i18n_extract_config_uses_its_translation_function() {
    let dir = i18n_project();
    write(
        dir.path(),
        "ui/package.json",
        "{\"dependencies\":{\"react\":\"19.0.0\"}}\n",
    );
    write(
        dir.path(),
        "ui/src/login.tsx",
        "export function Login() {\n  return <button>Sign in</button>;\n}\n",
    );
    let run = rasp(
        dir.path(),
        &["i18n", "extract", "--config", "ui/rasp.toml", "--json"],
    );
    assert_eq!(run.code, Some(0), "{}", run.both());
    let report: Value = serde_json::from_str(&run.stdout).unwrap();
    let finding = &report["findings"][0];
    assert_eq!(finding["path"], "src/login.tsx", "{report}");
    assert_eq!(finding["key"], "login.signIn", "{report}");
    assert_eq!(finding["replacement"], "{tr(\"login.signIn\")}", "{report}");
    assert_eq!(report["written"], false, "{report}");
}

#[test]
fn i18n_split_config_finds_every_locale_from_its_paths() {
    let dir = i18n_project();
    let run = rasp(
        dir.path(),
        &[
            "i18n",
            "split",
            "ui/text/app.en.json",
            "--all-locales",
            "--dry-run",
            "--config",
            "ui/rasp.toml",
        ],
    );
    assert_eq!(run.code, Some(0), "{}", run.both());
    for expected in [
        "text/app.en.json",
        "  text/app.en/a.json  1 key",
        "  text/app.en/b.json  1 key",
        "text/app.fr.json",
        "  text/app.fr/a.json  1 key",
    ] {
        assert!(run.has_line(expected), "missing {expected}\n{}", run.both());
    }
    assert!(!dir.path().join("ui/text/app.en").exists());
}

#[test]
fn i18n_split_then_merge_round_trips_a_dotted_file_name() {
    let dir = i18n_project();
    let split = rasp(
        dir.path(),
        &[
            "i18n",
            "split",
            "ui/text/app.en.json",
            "--remove",
            "--config",
            "ui/rasp.toml",
        ],
    );
    assert_eq!(split.code, Some(0), "{}", split.both());
    assert!(!dir.path().join("ui/text/app.en.json").exists());
    let merge = rasp(
        dir.path(),
        &[
            "i18n",
            "merge",
            "ui/text/app.en",
            "--config",
            "ui/rasp.toml",
        ],
    );
    assert_eq!(merge.code, Some(0), "{}", merge.both());
    assert!(
        merge.has_line("✓ merged into text/app.en.json"),
        "{}",
        merge.both()
    );
    assert_eq!(
        json_file(dir.path(), "ui/text/app.en.json"),
        json!({"a": {"x": "X"}, "b": {"y": "Y"}})
    );
    assert!(!dir.path().join("ui/text/app.json").exists());
}

#[test]
fn i18n_translate_config_adds_its_instructions_to_the_prompt() {
    let dir = i18n_project();
    let run = rasp(
        dir.path(),
        &[
            "i18n",
            "translate",
            "--print-prompt",
            "--config",
            "ui/rasp.toml",
        ],
    );
    assert_eq!(run.code, Some(0), "{}", run.both());
    assert!(run.has_line("Use informal tone."), "{}", run.both());
    assert!(run.stdout.contains("\"b.y\""), "{}", run.both());
}

fn translate_project() -> tempfile::TempDir {
    project(&[
        (
            "messages/en.json",
            "{\n  \"greet\": \"Hello {name}\",\n  \"save\": \"Save\"\n}\n",
        ),
        (
            "messages/fr.json",
            "{\n  \"greet\": \"Bonjour {name}\"\n}\n",
        ),
        ("messages/de.json", "{\n  \"greet\": \"Hallo {name}\"\n}\n"),
        (
            "reply.json",
            "{\"fr\":{\"save\":\"Enregistrer\"},\"de\":{\"save\":\"Speichern\"}}",
        ),
    ])
}

#[test]
fn i18n_translate_locale_limits_the_prompt() {
    let dir = translate_project();
    let run = rasp(
        dir.path(),
        &["i18n", "translate", "--print-prompt", "--locale", "de"],
    );
    assert_eq!(run.code, Some(0), "{}", run.both());
    assert!(run.has_line("- de: one, other"), "{}", run.both());
    assert!(run.stdout.contains("\"de\": {"), "{}", run.both());
    assert!(!run.stdout.contains("\"fr\""), "{}", run.both());
    assert!(!run.stdout.contains("- fr:"), "{}", run.both());
}

#[test]
fn i18n_translate_dry_run_validates_and_locale_limits_what_is_written() {
    let dir = translate_project();
    let fr = read(dir.path(), "messages/fr.json");
    let de = read(dir.path(), "messages/de.json");
    let dry = rasp(
        dir.path(),
        &["i18n", "translate", "--apply", "reply.json", "--dry-run"],
    );
    assert_eq!(dry.code, Some(0), "{}", dry.both());
    assert!(
        dry.has_line("✓ validated 2 translations in 2 files"),
        "{}",
        dry.both()
    );
    assert_eq!(read(dir.path(), "messages/fr.json"), fr);
    assert_eq!(read(dir.path(), "messages/de.json"), de);
    let applied = rasp(
        dir.path(),
        &[
            "i18n",
            "translate",
            "--apply",
            "reply.json",
            "--locale",
            "de",
        ],
    );
    assert_eq!(applied.code, Some(0), "{}", applied.both());
    assert!(
        applied.has_line("✓ wrote 1 translation in 1 file"),
        "{}",
        applied.both()
    );
    assert_eq!(read(dir.path(), "messages/fr.json"), fr);
    assert_eq!(
        json_file(dir.path(), "messages/de.json"),
        json!({"greet": "Hallo {name}", "save": "Speichern"})
    );
}

#[test]
fn audit_web_config_reads_that_file_and_roots_at_its_directory() {
    let dir = project(&[
        (
            "web/rasp.toml",
            "[audit.web]\ndir = \"dist\"\n\n[audit.web.static.rules]\nimage-dimensions = \"error\"\n",
        ),
        (
            "web/dist/index.html",
            "<!doctype html><html lang=en><head><meta name=viewport content=\"width=device-width\"><title>x</title></head><body><img src=a.png alt=a></body></html>",
        ),
    ]);
    let run = rasp(
        dir.path(),
        &["audit", "web", "--static-only", "--config", "web/rasp.toml"],
    );
    assert_eq!(run.code, Some(1), "{}", run.both());
    assert!(
        run.has_line(
            "dist/index.html:1 error image-dimensions <img src=\"a.png\"> is missing width or height"
        ),
        "{}",
        run.both()
    );
    let without = rasp(dir.path(), &["audit", "web", "--static-only"]);
    assert_eq!(without.code, Some(2), "{}", without.both());
    assert!(
        without.stderr.contains("rasp: nothing to audit"),
        "{}",
        without.both()
    );
}
