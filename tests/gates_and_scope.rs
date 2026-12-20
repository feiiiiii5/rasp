use std::path::Path;
use std::process::Command;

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

fn misspelled(word: &str) -> String {
    format!("{} {word}\n", typo())
}

fn finding(level: &str) -> String {
    format!("s.md:1:1: {level} [typos] `{}` should be `the`", typo())
}

fn line(run: &Run, expected: &str) -> bool {
    run.stdout.lines().any(|printed| printed == expected)
}

#[test]
fn lint_output_file_writes_the_report_to_the_file() {
    let dir = project(&[("a.py", "import os\n")]);
    let run = rasp(dir.path(), &["lint", "-o", "out.txt"]);
    assert_eq!(run.code, Some(1), "{}", run.both());
    assert!(!run.stdout.contains("F401"), "{}", run.both());
    let report = read(dir.path(), "out.txt");
    assert!(report.contains("a.py\n"), "{report}");
    assert!(report.contains("ruff/F401"), "{report}");
}

#[test]
fn lint_staged_lints_only_staged_files() {
    let dir = committed_repo();
    std::fs::write(dir.path().join("staged.py"), "import os\n").unwrap();
    std::fs::write(dir.path().join("loose.py"), "import sys\n").unwrap();
    git(dir.path(), &["add", "staged.py"]);
    let run = rasp(dir.path(), &["lint", "--staged"]);
    assert_eq!(run.code, Some(1), "{}", run.both());
    assert!(run.both().contains("staged.py"), "{}", run.both());
    assert!(!run.both().contains("loose.py"), "{}", run.both());
}

#[test]
fn spell_rule_runs_only_the_named_rules() {
    let dir = project(&[("s.md", misspelled("word").as_str())]);
    let typos = rasp(
        dir.path(),
        &["spell", "--rule", "typos", "--format", "compact"],
    );
    assert_eq!(typos.code, Some(1), "{}", typos.both());
    assert!(line(&typos, &finding("error")), "{}", typos.both());
    let other = rasp(
        dir.path(),
        &[
            "spell",
            "--rule",
            "trailing-whitespace",
            "--format",
            "compact",
        ],
    );
    assert_eq!(other.code, Some(0), "{}", other.both());
    assert!(!other.stdout.contains("[typos]"), "{}", other.both());
    let unknown = rasp(dir.path(), &["spell", "--rule", "nope"]);
    assert_eq!(unknown.code, Some(2), "{}", unknown.both());
    assert!(
        unknown.stderr.contains("unknown rule `nope`"),
        "{}",
        unknown.both()
    );
}

#[test]
fn spell_affected_checks_only_changed_packages() {
    let old = misspelled("old");
    let dir = project(&[
        ("pnpm-workspace.yaml", "packages:\n  - \"packages/*\"\n"),
        ("package.json", "{\"name\":\"root\",\"private\":true}\n"),
        (
            "packages/a/package.json",
            "{\"name\":\"a\",\"version\":\"0.0.0\"}\n",
        ),
        ("packages/a/old.md", old.as_str()),
        (
            "packages/b/package.json",
            "{\"name\":\"b\",\"version\":\"0.0.0\"}\n",
        ),
        ("packages/b/old.md", old.as_str()),
    ]);
    git(dir.path(), &["init", "-q", "-b", "main"]);
    git(dir.path(), &["add", "."]);
    git(dir.path(), &["commit", "-q", "--no-verify", "-m", "base"]);
    std::fs::write(dir.path().join("packages/a/new.md"), misspelled("new")).unwrap();
    for args in [
        &["spell", "--affected", "--format", "compact"][..],
        &["spell", "--affected=main", "--format", "compact"][..],
    ] {
        let run = rasp(dir.path(), args);
        assert_eq!(run.code, Some(1), "{args:?}: {}", run.both());
        assert!(
            run.stdout.contains("packages/a/new.md:1:1"),
            "{args:?}: {}",
            run.both()
        );
        assert!(
            run.stdout.contains("packages/a/old.md:1:1"),
            "{args:?}: {}",
            run.both()
        );
        assert!(
            !run.stdout.contains("packages/b/"),
            "{args:?}: {}",
            run.both()
        );
    }
    let all = rasp(dir.path(), &["spell", "--format", "compact"]);
    assert!(
        all.stdout.contains("packages/b/old.md:1:1"),
        "{}",
        all.both()
    );
}

#[test]
fn spell_config_reads_that_file_and_roots_at_its_directory() {
    let dir = project(&[
        ("app/rasp.toml", "[rules]\ntypos = \"warn\"\n"),
        ("app/s.md", misspelled("word").as_str()),
        ("top.md", misspelled("word").as_str()),
    ]);
    let run = rasp(
        dir.path(),
        &["spell", "--config", "app/rasp.toml", "--format", "compact"],
    );
    assert_eq!(run.code, Some(0), "{}", run.both());
    assert!(line(&run, &finding("warning")), "{}", run.both());
    assert!(!run.stdout.contains("top.md"), "{}", run.both());
}

#[test]
fn spell_exits_two_on_an_invalid_config() {
    let dir = project(&[("rasp.toml", "bogus = 1\n"), ("s.md", "fine\n")]);
    let run = rasp(dir.path(), &["spell"]);
    assert_eq!(run.code, Some(2), "{}", run.both());
    assert!(
        run.stderr.contains("unknown field `bogus`"),
        "{}",
        run.both()
    );
}

const DIAMOND: &str = "[tasks.a]\nrun = \"echo a\"\n\n[tasks.b]\nrun = \"echo b\"\n\n[tasks.c]\nrun = \"echo c\"\ndeps = [\"a\", \"b\"]\n";

#[test]
fn plan_parallel_sets_how_many_tasks_run_at_once() {
    let dir = project(&[("rasp.toml", DIAMOND)]);
    for (n, header) in [
        (
            "1",
            "task c: 3 tasks, 3 would run, 0 cached, up to 1 at once",
        ),
        (
            "4",
            "task c: 3 tasks, 3 would run, 0 cached, up to 4 at once",
        ),
    ] {
        let run = rasp(dir.path(), &["plan", "c", "--parallel", n]);
        assert_eq!(run.code, Some(0), "{}", run.both());
        assert_eq!(run.stdout.lines().next(), Some(header), "{}", run.both());
        assert!(
            line(&run, "  c  uncached  echo c  <- a, b"),
            "{}",
            run.both()
        );
    }
}

#[test]
fn plan_config_reads_that_file() {
    let dir = project(&[("conf/other.toml", DIAMOND)]);
    let run = rasp(dir.path(), &["plan", "c", "--config", "conf/other.toml"]);
    assert_eq!(run.code, Some(0), "{}", run.both());
    assert!(run.stdout.starts_with("task c: 3 tasks"), "{}", run.both());
    let without = rasp(dir.path(), &["plan", "c"]);
    assert_eq!(without.code, Some(2), "{}", without.both());
    assert!(
        without.stderr.contains("no task or pipeline named `c`"),
        "{}",
        without.both()
    );
}

#[test]
fn plan_exits_two_on_an_invalid_config_and_a_cycle() {
    let dir = project(&[("rasp.toml", "bogus = 1\n")]);
    let invalid = rasp(dir.path(), &["plan"]);
    assert_eq!(invalid.code, Some(2), "{}", invalid.both());
    assert!(
        invalid.stderr.contains("unknown field `bogus`"),
        "{}",
        invalid.both()
    );
    std::fs::write(
        dir.path().join("rasp.toml"),
        "[tasks.a]\nrun = \"echo a\"\ndeps = [\"b\"]\n\n[tasks.b]\nrun = \"echo b\"\ndeps = [\"a\"]\n",
    )
    .unwrap();
    let cycle = rasp(dir.path(), &["plan", "a"]);
    assert_eq!(cycle.code, Some(2), "{}", cycle.both());
    assert!(
        cycle
            .stderr
            .contains("rasp: task dependency cycle: a -> b -> a"),
        "{}",
        cycle.both()
    );
}

#[test]
fn deadcode_exits_two_when_it_cannot_run() {
    let dir = project(&[
        (
            "package.json",
            "{\"name\":\"x\",\"version\":\"0.0.0\",\"main\":\"index.js\"}\n",
        ),
        ("index.js", "module.exports = 1;\n"),
    ]);
    let missing = rasp(dir.path(), &["deadcode", "nope-dir"]);
    assert_eq!(missing.code, Some(2), "{}", missing.both());
    assert!(
        missing.stderr.starts_with("rasp: no such path nope-dir"),
        "{}",
        missing.both()
    );
    let no_config = rasp(
        dir.path(),
        &["deadcode", "--lang", "js", "--config", "missing.json"],
    );
    assert_eq!(no_config.code, Some(2), "{}", no_config.both());
    assert!(
        no_config.stderr.contains("rasp: cannot read missing.json"),
        "{}",
        no_config.both()
    );
    std::fs::write(dir.path().join("knip.json"), "{ not json\n").unwrap();
    let broken = rasp(dir.path(), &["deadcode", "--lang", "js"]);
    assert_eq!(broken.code, Some(2), "{}", broken.both());
    assert!(
        broken.stderr.contains("rasp: cannot parse"),
        "{}",
        broken.both()
    );
    assert!(broken.stderr.contains("knip.json"), "{}", broken.both());
}

#[test]
fn files_exits_two_on_a_bad_argument() {
    let dir = project(&[("a.txt", "a\n")]);
    for (args, needle) in [
        (
            &["files", "--bogus-flag"][..],
            "unexpected argument '--bogus-flag'",
        ),
        (&["files", "-t", "q"][..], "invalid value 'q'"),
        (&["files", "--max-depth", "abc"][..], "invalid value 'abc'"),
    ] {
        let run = rasp(dir.path(), args);
        assert_eq!(run.code, Some(2), "{args:?}: {}", run.both());
        assert!(run.stderr.contains(needle), "{args:?}: {}", run.both());
    }
}

#[test]
fn session_start_prints_plain_context_for_claude_and_windsurf() {
    let dir = project(&[("Cargo.toml", "[workspace]\n")]);
    let claude = rasp(dir.path(), &["hook", "claude", "session-start"]);
    let windsurf = rasp(dir.path(), &["hook", "windsurf", "session-start"]);
    for run in [&claude, &windsurf] {
        assert_eq!(run.code, Some(0), "{}", run.both());
        assert!(
            run.stdout.starts_with("rasp project context\n"),
            "{}",
            run.both()
        );
        assert!(line(run, "package managers: cargo"), "{}", run.both());
        assert!(
            line(run, "monorepo markers: Cargo.toml [workspace]"),
            "{}",
            run.both()
        );
    }
    assert_eq!(claude.stdout, windsurf.stdout);
}
