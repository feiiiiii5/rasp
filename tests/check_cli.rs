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

fn command(dir: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_rasp"));
    let _ = command
        .args(args)
        .current_dir(dir)
        .env("NO_COLOR", "1")
        .env("RASP_NO_CACHE", "1")
        .env("GIT_CEILING_DIRECTORIES", dir.parent().unwrap())
        .env_remove("GITHUB_ACTIONS")
        .env_remove("GITHUB_STEP_SUMMARY")
        .env_remove("RASP_CACHE_DIR");
    command
}

fn finish(command: &mut Command) -> Run {
    let out = command.output().unwrap();
    Run {
        code: out.status.code(),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    }
}

fn rasp(dir: &Path, args: &[&str]) -> Run {
    finish(&mut command(dir, args))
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

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .args(["-c", "user.name=demo", "-c", "user.email=demo@example.com"])
        .args(args)
        .current_dir(dir)
        .env_remove("GIT_DIR")
        .env_remove("GIT_INDEX_FILE")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn committed_repo() -> tempfile::TempDir {
    let dir = project(&[("base.txt", "ok\n")]);
    git(dir.path(), &["init", "-q", "-b", "main"]);
    git(dir.path(), &["add", "."]);
    git(dir.path(), &["commit", "-q", "--no-verify", "-m", "base"]);
    dir
}

fn read(dir: &Path, path: &str) -> String {
    std::fs::read_to_string(dir.join(path)).unwrap()
}

fn typo() -> String {
    ["t", "eh"].concat()
}

const TRAILING: &str = "a.txt:1:6: warning [trailing-whitespace] trailing whitespace";

#[test]
fn check_deny_warnings_turns_a_warning_into_exit_one() {
    let dir = project(&[("a.txt", "a = 1   \n")]);
    let plain = rasp(dir.path(), &["check", "-q"]);
    assert_eq!(plain.code, Some(0), "{}", plain.both());
    assert!(
        plain.stdout.contains("0 errors and 1 warning in 1 file"),
        "{}",
        plain.both()
    );
    let denied = rasp(dir.path(), &["check", "-q", "--deny-warnings"]);
    assert_eq!(denied.code, Some(1), "{}", denied.both());
    assert!(
        denied.stdout.contains("0 errors and 1 warning in 1 file"),
        "{}",
        denied.both()
    );
}

#[test]
fn spell_deny_warnings_turns_a_warning_into_exit_one() {
    let dir = project(&[("rasp.toml", "[rules]\ntypos = \"warn\"\n")]);
    std::fs::write(dir.path().join("s.md"), format!("{} word\n", typo())).unwrap();
    let plain = rasp(dir.path(), &["spell", "-q"]);
    assert_eq!(plain.code, Some(0), "{}", plain.both());
    assert!(
        plain.stdout.contains("0 errors and 1 warning in 1 file"),
        "{}",
        plain.both()
    );
    let denied = rasp(dir.path(), &["spell", "-q", "--deny-warnings"]);
    assert_eq!(denied.code, Some(1), "{}", denied.both());
}

#[test]
fn env_check_deny_warnings_turns_a_warning_into_exit_one() {
    let dir = project(&[
        (
            "rasp.toml",
            "[env]\nfiles = [\".env\"]\n\n[env.vars.PORT]\ntype = \"int\"\nrequired = true\n",
        ),
        (".env", "PORT=8080\nUNKNOWN=1\n"),
    ]);
    let unknown = ".env:2:1: warning [env-unknown] UNKNOWN is not declared in the env schema";
    let plain = rasp(dir.path(), &["env", "check", "--format", "compact"]);
    assert_eq!(plain.code, Some(0), "{}", plain.both());
    assert!(plain.stdout.contains(unknown), "{}", plain.both());
    let denied = rasp(
        dir.path(),
        &["env", "check", "--format", "compact", "--deny-warnings"],
    );
    assert_eq!(denied.code, Some(1), "{}", denied.both());
    assert!(denied.stdout.contains(unknown), "{}", denied.both());
}

#[test]
fn check_writes_sarif_for_code_scanning() {
    let dir = project(&[("a.txt", "a = 1   \n")]);
    let run = rasp(dir.path(), &["check", "--format", "sarif"]);
    assert_eq!(run.code, Some(0), "{}", run.both());
    let sarif: Value = serde_json::from_str(&run.stdout).unwrap();
    assert_eq!(sarif["version"], "2.1.0");
    let report = &sarif["runs"][0];
    assert_eq!(report["tool"]["driver"]["name"], "rasp");
    let rule = &report["tool"]["driver"]["rules"][0];
    assert_eq!(rule["id"], "trailing-whitespace");
    assert!(
        rule["helpUri"]
            .as_str()
            .unwrap()
            .ends_with("#trailing-whitespace"),
        "{rule}"
    );
    let result = &report["results"][0];
    assert_eq!(result["ruleId"], "trailing-whitespace");
    assert_eq!(result["level"], "warning");
    let location = &result["locations"][0]["physicalLocation"];
    assert_eq!(location["artifactLocation"]["uri"], "a.txt");
    assert_eq!(location["region"]["startLine"], 1);
    assert_eq!(location["region"]["startColumn"], 6);
    assert_eq!(location["region"]["endColumn"], 9);
}

#[test]
fn check_prints_github_annotations_on_request_and_inside_actions() {
    let dir = project(&[("a.txt", "a = 1   \n")]);
    let annotation = "::warning file=a.txt,line=1,col=6,endLine=1,endColumn=9,title=rasp trailing-whitespace::trailing whitespace";
    let asked = rasp(dir.path(), &["check", "--format", "github"]);
    assert_eq!(asked.code, Some(0), "{}", asked.both());
    assert_eq!(
        asked.stdout.lines().next(),
        Some(annotation),
        "{}",
        asked.both()
    );
    let inside = finish(command(dir.path(), &["check"]).env("GITHUB_ACTIONS", "true"));
    assert_eq!(inside.code, Some(0), "{}", inside.both());
    assert_eq!(
        inside.stdout.lines().next(),
        Some(annotation),
        "{}",
        inside.both()
    );
}

#[test]
fn check_fix_repairs_every_fixable_rule() {
    let source = "// one \u{2014} two\nzero\u{200B}width\ncurly \u{201C}q\u{201D}\r\nno newline";
    let dir = project(&[
        ("f.ts", source),
        (
            "rasp.toml",
            "preset = \"strict\"\n\n[rules]\nno-comments = \"off\"\n",
        ),
    ]);
    let found = rasp(dir.path(), &["check", "--format", "compact", "f.ts"]);
    assert_eq!(found.code, Some(1), "{}", found.both());
    let rules: Vec<&str> = found
        .stdout
        .lines()
        .filter_map(|line| line.split_once(" [")?.1.split_once(']'))
        .map(|(rule, _)| rule)
        .collect();
    assert_eq!(
        rules,
        [
            "no-em-dash",
            "invisible-unicode",
            "no-smart-quotes",
            "no-smart-quotes",
            "no-crlf",
            "final-newline"
        ],
        "{}",
        found.both()
    );
    let fixed = rasp(dir.path(), &["check", "--fix", "-q", "f.ts"]);
    assert_eq!(fixed.code, Some(0), "{}", fixed.both());
    assert!(
        fixed.stdout.contains("fixed 6 problems in 1 file"),
        "{}",
        fixed.both()
    );
    assert_eq!(
        read(dir.path(), "f.ts"),
        "// one, two\nzerowidth\ncurly \"q\"\nno newline\n"
    );
    let again = rasp(dir.path(), &["check", "f.ts"]);
    assert_eq!(again.code, Some(0), "{}", again.both());
}

#[test]
fn check_fix_keeps_the_joiners_that_words_and_emoji_need() {
    let source = "می\u{200C}خواهم وب\u{200C} و Hook\u{200C}ها\n\
        অর\u{200D}্যাক ক্\u{200C}ষ स्\u{200D}टोर\n\
        ภาษา\u{200B}ไทย ភាសា\u{200B}ខ្មែរ\n\
        👩\u{200D}👩\u{200D}👧 🧑🏼\u{200D}🏭 🏳️\u{200D}🌈 🤷\u{200D}♂️ 🐈\u{200D}⬛\n";
    let dir = project(&[
        ("words.md", source),
        (
            "stray.md",
            "is\u{200C}Admin is\u{200D}Admin 👩\u{200D} is\u{200B}Admin\n",
        ),
    ]);
    let fixed = rasp(dir.path(), &["check", "--fix"]);
    assert_eq!(fixed.code, Some(0), "{}", fixed.both());
    assert_eq!(read(dir.path(), "words.md"), source);
    assert_eq!(read(dir.path(), "stray.md"), "isAdmin isAdmin 👩 isAdmin\n");
}

#[test]
fn staged_checks_only_what_is_staged() {
    let dir = committed_repo();
    std::fs::write(dir.path().join("staged.txt"), "b = 2   \n").unwrap();
    std::fs::write(dir.path().join("unstaged.txt"), "c = 3   \n").unwrap();
    git(dir.path(), &["add", "staged.txt"]);
    let run = rasp(dir.path(), &["check", "--staged", "--format", "compact"]);
    assert_eq!(run.code, Some(0), "{}", run.both());
    assert!(
        run.stdout
            .contains("staged.txt:1:6: warning [trailing-whitespace] trailing whitespace"),
        "{}",
        run.both()
    );
    assert!(!run.stdout.contains("unstaged.txt"), "{}", run.both());
    let changed = rasp(
        dir.path(),
        &["check", "--changed", "HEAD", "--format", "compact"],
    );
    assert_eq!(changed.code, Some(0), "{}", changed.both());
    assert!(
        changed.stdout.contains("staged.txt:1:6"),
        "{}",
        changed.both()
    );
    assert!(
        changed.stdout.contains("unstaged.txt:1:6"),
        "{}",
        changed.both()
    );
    assert!(!changed.stdout.contains("base.txt"), "{}", changed.both());
}

#[test]
fn spell_staged_and_changed_follow_git() {
    let dir = committed_repo();
    let line = format!("{}\n", typo());
    std::fs::write(dir.path().join("staged.md"), &line).unwrap();
    std::fs::write(dir.path().join("unstaged.md"), &line).unwrap();
    git(dir.path(), &["add", "staged.md"]);
    let staged = rasp(dir.path(), &["spell", "--staged", "--format", "compact"]);
    assert_eq!(staged.code, Some(1), "{}", staged.both());
    assert!(
        staged.stdout.contains(&format!(
            "staged.md:1:1: error [typos] `{}` should be `the`",
            typo()
        )),
        "{}",
        staged.both()
    );
    assert!(!staged.stdout.contains("unstaged.md"), "{}", staged.both());
    let changed = rasp(
        dir.path(),
        &["spell", "--changed", "HEAD", "--format", "compact"],
    );
    assert_eq!(changed.code, Some(1), "{}", changed.both());
    assert!(
        changed.stdout.contains("staged.md:1:1"),
        "{}",
        changed.both()
    );
    assert!(
        changed.stdout.contains("unstaged.md:1:1"),
        "{}",
        changed.both()
    );
}

#[test]
fn check_exits_two_when_it_cannot_run() {
    let dir = project(&[("a.txt", "ok\n")]);
    let missing = rasp(dir.path(), &["check", "nope.txt"]);
    assert_eq!(missing.code, Some(2), "{}", missing.both());
    assert!(
        missing.stderr.starts_with("rasp: no such path nope.txt"),
        "{}",
        missing.both()
    );
    for args in [
        &["check", "--staged"][..],
        &["check", "--changed", "main"][..],
    ] {
        let run = rasp(dir.path(), args);
        assert_eq!(run.code, Some(2), "{args:?}: {}", run.both());
        assert!(
            run.stderr.contains("rasp: not inside a git repository"),
            "{args:?}: {}",
            run.both()
        );
    }
    let affected = rasp(dir.path(), &["check", "--affected=main"]);
    assert_eq!(affected.code, Some(2), "{}", affected.both());
    assert!(
        affected.stderr.contains("rasp: no workspace found"),
        "{}",
        affected.both()
    );
}

#[test]
fn rasp_with_no_subcommand_is_check() {
    let dir = project(&[("t.txt", "x   \n")]);
    let run = rasp(dir.path(), &["-q"]);
    assert_eq!(run.code, Some(0), "{}", run.both());
    assert!(
        run.stdout.contains("0 errors and 1 warning in 1 file"),
        "{}",
        run.both()
    );
    let fixed = rasp(dir.path(), &["--fix", "-q"]);
    assert_eq!(fixed.code, Some(0), "{}", fixed.both());
    assert_eq!(read(dir.path(), "t.txt"), "x\n");
}

#[test]
fn rasp_with_a_path_checks_only_that_path() {
    let dir = project(&[("a.txt", "a = 1   \n"), ("b.txt", "b = 2   \n")]);
    let run = rasp(dir.path(), &["a.txt", "--format", "compact"]);
    assert_eq!(run.code, Some(0), "{}", run.both());
    assert!(run.stdout.contains(TRAILING), "{}", run.both());
    assert!(!run.stdout.contains("b.txt"), "{}", run.both());
}

#[test]
fn an_unknown_key_in_a_table_is_named_with_its_table_on_one_line() {
    let dir = project(&[
        ("t.txt", "ok\n"),
        ("rasp.toml", "[agents]\nautofx = true\n"),
    ]);
    let run = rasp(dir.path(), &["check"]);
    assert_eq!(run.code, Some(2), "{}", run.both());
    assert!(
        run.stderr
            .contains("unknown field `autofx`, expected `autofix` in [agents]\n"),
        "{}",
        run.both()
    );
    assert_eq!(run.stderr.lines().count(), 1, "{}", run.both());
}

#[test]
fn rasp_with_no_subcommand_rejects_an_unknown_config_key() {
    let dir = project(&[("t.txt", "ok\n"), ("rasp.toml", "bogus = 1\n")]);
    let run = rasp(dir.path(), &[]);
    assert_eq!(run.code, Some(2), "{}", run.both());
    assert!(
        run.stderr.contains("unknown field `bogus`"),
        "{}",
        run.both()
    );
}
