use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_rasp"))
}

fn git_in(dir: &Path, args: &[&str]) -> Output {
    Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("RASP_BIN", bin())
        .env_remove("RASP_SKIP_HOOKS")
        .env_remove("GIT_DIR")
        .env_remove("GIT_INDEX_FILE")
        .output()
        .unwrap()
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = git_in(dir, args);
    assert!(
        out.status.success(),
        "git {args:?} failed: {}{}",
        text(&out.stdout),
        text(&out.stderr)
    );
    text(&out.stdout)
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn rasp(dir: &Path, args: &[&str]) -> Output {
    Command::new(bin())
        .args(args)
        .current_dir(dir)
        .env("RASP_BIN", bin())
        .env_remove("RASP_SKIP_HOOKS")
        .env("NO_COLOR", "1")
        .output()
        .unwrap()
}

fn init(dir: &Path) {
    for args in [
        vec!["init", "-q", "-b", "main"],
        vec!["config", "user.email", "dev@example.com"],
        vec!["config", "user.name", "dev"],
        vec!["config", "commit.gpgsign", "false"],
        vec!["config", "core.autocrlf", "false"],
    ] {
        drop(git(dir, &args));
    }
}

fn repo(config: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    init(dir.path());
    write(dir.path(), "rasp.toml", config);
    drop(git(dir.path(), &["add", "rasp.toml"]));
    drop(git(dir.path(), &["commit", "-q", "-m", "init"]));
    dir
}

fn write(dir: &Path, path: &str, content: &str) {
    let path = dir.join(path);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, content).unwrap();
}

fn read(dir: &Path, path: &str) -> String {
    std::fs::read_to_string(dir.join(path)).unwrap_or_default()
}

fn install(dir: &Path) {
    let out = rasp(dir, &["hooks", "install"]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}{}",
        text(&out.stdout),
        text(&out.stderr)
    );
}

fn commit(dir: &Path, message: &str) -> Output {
    git_in(dir, &["commit", "-q", "-m", message])
}

fn committed(dir: &Path, path: &str) -> String {
    git(dir, &["show", &format!("HEAD:{path}")])
}

#[test]
fn install_list_and_uninstall() {
    let dir = repo(
        "[hooks.pre-commit]\ncommands = [{ name = \"hello\", run = \"true\" }]\n[hooks.commit-msg]\nconventional = true\n",
    );
    let hooks = dir.path().join(".git/hooks");
    std::fs::create_dir_all(&hooks).unwrap();
    std::fs::write(hooks.join("pre-commit"), "#!/bin/sh\necho old\n").unwrap();
    let blocked = rasp(dir.path(), &["hooks", "install"]);
    assert_eq!(blocked.status.code(), Some(1), "{}", text(&blocked.stdout));
    assert!(
        text(&blocked.stdout).contains("--force"),
        "{}",
        text(&blocked.stdout)
    );
    assert!(
        read(dir.path(), ".git/hooks/commit-msg").contains("rasp-managed-hook"),
        "commit-msg written"
    );
    let forced = rasp(dir.path(), &["hooks", "install", "--force"]);
    assert_eq!(forced.status.code(), Some(0), "{}", text(&forced.stderr));
    assert!(
        read(dir.path(), ".git/hooks/pre-commit.pre-rasp").contains("echo old"),
        "backup"
    );
    let listed = text(&rasp(dir.path(), &["hooks", "list"]).stdout);
    assert!(
        listed.contains("pre-commit (installed, sequential)"),
        "{listed}"
    );
    assert!(listed.contains("hello: true"), "{listed}");
    assert!(listed.contains("conventional commits"), "{listed}");
    let json: serde_json::Value =
        serde_json::from_slice(&rasp(dir.path(), &["hooks", "list", "--json"]).stdout).unwrap();
    assert_eq!(json["hooks"][1]["hook"], "pre-commit", "{json}");
    assert_eq!(json["hooks"][1]["installed"], true, "{json}");
    write(
        dir.path(),
        "rasp.toml",
        "[hooks.pre-commit]\ncommands = [{ run = \"true\" }]\n",
    );
    let reinstall = text(&rasp(dir.path(), &["hooks", "install"]).stdout);
    assert!(reinstall.contains("removed commit-msg"), "{reinstall}");
    let removed = text(&rasp(dir.path(), &["hooks", "uninstall"]).stdout);
    assert!(removed.contains("removed pre-commit"), "{removed}");
    assert!(
        read(dir.path(), ".git/hooks/pre-commit").contains("echo old"),
        "restored"
    );
    assert!(!dir.path().join(".git/hooks/commit-msg").exists(), "gone");
}

#[test]
fn rejects_unknown_hook_names() {
    let dir = repo("[hooks.pre-landing]\ncommands = [{ run = \"true\" }]\n");
    let out = rasp(dir.path(), &["hooks", "install"]);
    assert_eq!(out.status.code(), Some(2), "{}", text(&out.stderr));
    assert!(
        text(&out.stderr).contains("not a git hook"),
        "{}",
        text(&out.stderr)
    );
}

#[test]
fn pre_commit_filters_staged_files_by_glob() {
    let dir = repo(
        r#"
[[hooks.pre-commit.commands]]
name = "ts"
run = "echo {staged_files} > ts.log"
glob = "*.ts"
exclude = ["vendor/**"]

[[hooks.pre-commit.commands]]
name = "md"
run = "echo md > md.log"
glob = "*.md"

[[hooks.pre-commit.commands]]
name = "regex"
run = "echo {files} > re.log"
regex = "^src/"
exclude_regex = "skip"
"#,
    );
    install(dir.path());
    write(dir.path(), "src/a.ts", "a\n");
    write(dir.path(), "src/my file.ts", "b\n");
    write(dir.path(), "src/skip.ts", "c\n");
    write(dir.path(), "vendor/v.ts", "v\n");
    write(dir.path(), "b.py", "b\n");
    write(dir.path(), "unstaged.ts", "u\n");
    drop(git(dir.path(), &["add", "src", "vendor", "b.py"]));
    let out = commit(dir.path(), "feat: add");
    assert!(out.status.success(), "{}", text(&out.stderr));
    let ts = read(dir.path(), "ts.log");
    assert!(
        ts.contains("src/a.ts") && ts.contains("src/my file.ts"),
        "{ts}"
    );
    assert!(
        !ts.contains("vendor") && !ts.contains("unstaged") && !ts.contains("b.py"),
        "{ts}"
    );
    assert!(
        !dir.path().join("md.log").exists(),
        "md skipped without matches"
    );
    let re = read(dir.path(), "re.log");
    assert!(re.contains("src/a.ts") && !re.contains("skip"), "{re}");
    let stderr = text(&out.stderr);
    assert!(
        stderr.contains("skip md") && stderr.contains("no matching files"),
        "{stderr}"
    );
}

#[test]
fn failing_command_blocks_the_commit_and_fail_fast_stops() {
    let dir = repo(
        "[hooks.pre-commit]\ncommands = [{ name = \"bad\", run = \"exit 3\" }, { name = \"after\", run = \"touch after.log\" }]\n",
    );
    install(dir.path());
    write(dir.path(), "a.txt", "a\n");
    drop(git(dir.path(), &["add", "a.txt"]));
    let out = commit(dir.path(), "feat: a");
    assert!(!out.status.success(), "commit blocked");
    let stderr = text(&out.stderr);
    assert!(
        stderr.contains("fail bad") && stderr.contains("exit 3"),
        "{stderr}"
    );
    assert!(stderr.contains("stop after"), "{stderr}");
    assert!(!dir.path().join("after.log").exists(), "fail fast");
    write(
        dir.path(),
        "rasp.toml",
        "[hooks.pre-commit]\nfail_fast = false\ncommands = [{ name = \"bad\", run = \"exit 3\" }, { name = \"after\", run = \"touch after.log\" }]\n",
    );
    let out = commit(dir.path(), "feat: a");
    assert!(!out.status.success(), "still blocked");
    assert!(dir.path().join("after.log").exists(), "kept going");
}

#[test]
fn parallel_runs_together_and_reports_output() {
    let dir = repo(
        r#"
[hooks.pre-commit]
parallel = true
[[hooks.pre-commit.commands]]
name = "one"
run = "echo from-one; touch one.start; i=0; while [ ! -f two.start ] && [ $i -lt 200 ]; do sleep 0.1; i=$((i+1)); done; test -f two.start && touch one.log"
[[hooks.pre-commit.commands]]
name = "two"
run = "echo from-two; touch two.start; i=0; while [ ! -f one.start ] && [ $i -lt 200 ]; do sleep 0.1; i=$((i+1)); done; test -f one.start && touch two.log"
"#,
    );
    install(dir.path());
    write(dir.path(), "a.txt", "a\n");
    drop(git(dir.path(), &["add", "a.txt"]));
    let out = commit(dir.path(), "feat: a");
    assert!(out.status.success(), "{}", text(&out.stderr));
    let stderr = text(&out.stderr);
    assert!(
        stderr.contains("from-one") && stderr.contains("from-two"),
        "{stderr}"
    );
    assert!(
        dir.path().join("one.log").exists() && dir.path().join("two.log").exists(),
        "each command saw the other one running"
    );
    write(
        dir.path(),
        "rasp.toml",
        "[hooks.pre-commit]\nparallel = true\ncommands = [{ name = \"bad\", run = \"exit 1\" }, { name = \"slow\", run = \"sleep 5; touch slow.log\" }]\n",
    );
    write(dir.path(), "b.txt", "b\n");
    drop(git(dir.path(), &["add", "b.txt"]));
    let started = std::time::Instant::now();
    let out = commit(dir.path(), "feat: b");
    assert!(!out.status.success(), "blocked");
    assert!(
        started.elapsed().as_secs() < 4,
        "fail fast killed the slow job"
    );
    assert!(
        text(&out.stderr).contains("stop slow"),
        "{}",
        text(&out.stderr)
    );
    assert!(!dir.path().join("slow.log").exists(), "slow job killed");
}

#[cfg(windows)]
#[test]
fn a_killed_rasp_takes_its_commands_down() {
    for parallel in [true, false] {
        let dir = repo(&format!(
            "[hooks.pre-commit]\nparallel = {parallel}\ncommands = [{{ name = \"slow\", run = \"touch began.log; sleep 4; touch slow.log\" }}]\n",
        ));
        write(dir.path(), "a.txt", "a\n");
        drop(git(dir.path(), &["add", "a.txt"]));
        let mut child = Command::new(bin())
            .args(["hooks", "run", "pre-commit"])
            .current_dir(dir.path())
            .env_remove("RASP_SKIP_HOOKS")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let started = std::time::Instant::now();
        while !dir.path().join("began.log").exists() {
            assert!(
                started.elapsed().as_secs() < 30,
                "the command never started"
            );
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        child.kill().unwrap();
        drop(child.wait());
        std::thread::sleep(std::time::Duration::from_secs(6));
        assert!(
            !dir.path().join("slow.log").exists(),
            "the command outlived rasp, parallel = {parallel}"
        );
    }
}

#[test]
fn a_background_process_outlives_the_command_that_started_it() {
    for parallel in [true, false] {
        let dir = repo(&format!(
            "[hooks.pre-commit]\nparallel = {parallel}\ncommands = [{{ name = \"start\", run = \"(sleep 2; touch late.log) > /dev/null 2>&1 &\" }}]\n",
        ));
        write(dir.path(), "a.txt", "a\n");
        drop(git(dir.path(), &["add", "a.txt"]));
        let out = rasp(dir.path(), &["hooks", "run", "pre-commit"]);
        assert!(out.status.success(), "{}", text(&out.stderr));
        let ended = std::time::Instant::now();
        while !dir.path().join("late.log").exists() {
            assert!(
                ended.elapsed().as_secs() < 15,
                "the background process was stopped, parallel = {parallel}"
            );
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }
}

#[test]
fn skip_env_and_skip_option() {
    let dir = repo(
        "[hooks.pre-commit]\ncommands = [{ name = \"bad\", run = \"exit 1\" }, { name = \"off\", run = \"exit 1\", skip = true }, { name = \"ok\", run = \"touch ok.log\" }]\n",
    );
    install(dir.path());
    write(dir.path(), "a.txt", "a\n");
    drop(git(dir.path(), &["add", "a.txt"]));
    let skipped = Command::new("git")
        .args(["commit", "-q", "-m", "feat: a"])
        .current_dir(dir.path())
        .env("RASP_BIN", bin())
        .env("RASP_SKIP_HOOKS", "bad")
        .output()
        .unwrap();
    assert!(skipped.status.success(), "{}", text(&skipped.stderr));
    assert!(
        dir.path().join("ok.log").exists(),
        "other commands still ran"
    );
    assert!(
        text(&skipped.stderr).contains("RASP_SKIP_HOOKS"),
        "{}",
        text(&skipped.stderr)
    );
    write(dir.path(), "b.txt", "b\n");
    drop(git(dir.path(), &["add", "b.txt"]));
    let all = Command::new("git")
        .args(["commit", "-q", "-m", "feat: b"])
        .current_dir(dir.path())
        .env("RASP_BIN", bin())
        .env("RASP_SKIP_HOOKS", "1")
        .output()
        .unwrap();
    assert!(all.status.success(), "{}", text(&all.stderr));
    assert!(all.stderr.is_empty(), "{}", text(&all.stderr));
}

#[test]
fn restages_files_fixed_by_rasp_fmt() {
    let dir = repo(
        "[hooks.pre-commit]\ncommands = [{ name = \"fmt\", run = \"\\\"$RASP_BIN\\\" fmt {staged_files}\", glob = \"*.json\" }]\n",
    );
    install(dir.path());
    write(dir.path(), "a.json", "{\"a\":1,\n\"b\":[1,2]}\n");
    write(dir.path(), "other.json", "{\"x\":1}\n");
    drop(git(dir.path(), &["add", "a.json"]));
    let out = commit(dir.path(), "feat: json");
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(
        committed(dir.path(), "a.json"),
        "{ \"a\": 1, \"b\": [1, 2] }\n",
        "fixed content committed"
    );
    assert!(
        text(&out.stderr).contains("restaged 1 fixed file"),
        "{}",
        text(&out.stderr)
    );
    assert_eq!(
        read(dir.path(), "other.json"),
        "{\"x\":1}\n",
        "unstaged file untouched"
    );
    assert_eq!(
        git(dir.path(), &["status", "--porcelain", "a.json"]),
        "",
        "clean"
    );
}

#[test]
fn partial_staging_keeps_unstaged_hunks() {
    let dir = repo(
        "[hooks.pre-commit]\ncommands = [{ name = \"ws\", run = \"\\\"$RASP_BIN\\\" check --fix --rule trailing-whitespace {staged_files}\" }]\n",
    );
    let original: String = (1..=12)
        .flat_map(|n| ["line ".to_owned(), n.to_string(), "\n".to_owned()])
        .collect();
    write(dir.path(), "notes.txt", &original);
    drop(git(dir.path(), &["add", "notes.txt"]));
    drop(git(dir.path(), &["commit", "-q", "-m", "base"]));
    install(dir.path());
    let staged = original.replacen("line 1\n", "line 1 staged   \n", 1);
    write(dir.path(), "notes.txt", &staged);
    drop(git(dir.path(), &["add", "notes.txt"]));
    let worktree = staged.replacen("line 12\n", "line 12 unstaged\n", 1);
    write(dir.path(), "notes.txt", &worktree);
    let out = commit(dir.path(), "feat: notes");
    assert!(out.status.success(), "{}", text(&out.stderr));
    let head = committed(dir.path(), "notes.txt");
    assert!(
        head.starts_with("line 1 staged\n"),
        "fixed in commit: {head}"
    );
    assert!(
        head.contains("line 12\n") && !head.contains("unstaged"),
        "no unstaged hunk: {head}"
    );
    let now = read(dir.path(), "notes.txt");
    assert!(
        now.starts_with("line 1 staged\n"),
        "fix kept in worktree: {now}"
    );
    assert!(
        now.contains("line 12 unstaged"),
        "unstaged hunk restored: {now}"
    );
    assert!(
        !dir.path().join(".git/rasp-unstaged").exists(),
        "folder cleaned"
    );
    let diff = git(dir.path(), &["diff", "--name-only"]);
    assert_eq!(diff.trim(), "notes.txt", "still unstaged");
}

#[test]
fn partial_staging_restores_on_failure_and_without_stash() {
    let dir = repo(
        "[hooks.pre-commit]\ncommands = [{ run = \"git diff --quiet || echo dirty > state.log; exit 1\" }]\n",
    );
    write(dir.path(), "a.txt", "one\ntwo\n");
    drop(git(dir.path(), &["add", "a.txt"]));
    drop(git(dir.path(), &["commit", "-q", "-m", "base"]));
    install(dir.path());
    write(dir.path(), "a.txt", "one!\ntwo\n");
    drop(git(dir.path(), &["add", "a.txt"]));
    write(dir.path(), "a.txt", "one!\ntwo!\n");
    let out = commit(dir.path(), "feat: a");
    assert!(!out.status.success(), "blocked");
    assert!(
        !dir.path().join("state.log").exists(),
        "hook saw a clean worktree"
    );
    assert_eq!(
        read(dir.path(), "a.txt"),
        "one!\ntwo!\n",
        "restored after failure"
    );
    write(
        dir.path(),
        "rasp.toml",
        "[hooks.pre-commit]\nstash_unstaged = false\ncommands = [{ run = \"git diff --quiet || echo dirty > state.log; exit 1\" }]\n",
    );
    let out = commit(dir.path(), "feat: a");
    assert!(!out.status.success(), "blocked");
    assert!(
        dir.path().join("state.log").exists(),
        "no stash means the hook sees unstaged edits"
    );
}

#[test]
fn commit_msg_validation() {
    let dir = repo(
        "[hooks.commit-msg]\nconventional = { types = [\"feat\", \"fix\"], scopes = [\"cli\", \"web\"], max_subject = 50 }\nai_attribution_allow = [\"cursoragent@cursor.com\"]\n",
    );
    install(dir.path());
    let attempt = |message: &str| {
        write(dir.path(), "f.txt", message);
        drop(git(dir.path(), &["add", "f.txt"]));
        commit(dir.path(), message)
    };
    let bad = attempt("added things");
    assert!(!bad.status.success(), "not conventional");
    assert!(
        text(&bad.stderr).contains("type(scope): description"),
        "{}",
        text(&bad.stderr)
    );
    let scope = attempt("feat(api): add");
    assert!(
        text(&scope.stderr).contains("scope `api`"),
        "{}",
        text(&scope.stderr)
    );
    assert!(!scope.status.success(), "bad scope");
    let dash = attempt("feat(cli): add \u{2014} stuff");
    assert!(
        dash.status.success(),
        "the recommended preset only warns: {}",
        text(&dash.stderr)
    );
    assert!(
        text(&dash.stderr).contains("em-dash"),
        "{}",
        text(&dash.stderr)
    );
    let ai = attempt("feat(cli): add\n\nCo-Authored-By: Claude <noreply@anthropic.com>");
    assert!(!ai.status.success(), "attribution");
    assert!(
        text(&ai.stderr).contains("AI attribution"),
        "{}",
        text(&ai.stderr)
    );
    let allowed = attempt("fix(web): ok\n\nCo-authored-by: Cursor <cursoragent@cursor.com>");
    assert!(allowed.status.success(), "{}", text(&allowed.stderr));
    let merge = attempt("Merge branch 'x'");
    assert!(merge.status.success(), "{}", text(&merge.stderr));
}

#[test]
fn commit_msg_em_dash_follows_rule_level() {
    let dir =
        repo("[rules]\nno-em-dash = \"off\"\n[hooks.commit-msg]\nai_attribution = \"warn\"\n");
    install(dir.path());
    write(dir.path(), "f.txt", "x");
    drop(git(dir.path(), &["add", "f.txt"]));
    let out = commit(
        dir.path(),
        "anything \u{2014} goes\n\nGenerated with Claude Code",
    );
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(text(&out.stderr).contains("warn"), "{}", text(&out.stderr));
    let manual = dir.path().join("msg.txt");
    std::fs::write(&manual, "feat: a \u{2014} b\n").unwrap();
    write(
        dir.path(),
        "rasp.toml",
        "[hooks.commit-msg]\nem_dash = \"error\"\n",
    );
    let out = rasp(dir.path(), &["hooks", "run", "commit-msg", "msg.txt"]);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
}

#[test]
fn hook_args_env_root_and_prepare_commit_msg() {
    let dir = repo(
        r#"
[[hooks.prepare-commit-msg.commands]]
run = "printf '%s\n' \"$1\" {2} > args.log; echo \"$RASP_HOOK $GREETING\" >> args.log"
env = { GREETING = "hi" }

[[hooks.pre-commit.commands]]
run = "pwd > ../root.log; echo {staged_files} >> ../root.log"
root = "pkg"
"#,
    );
    install(dir.path());
    write(dir.path(), "pkg/src/a.ts", "a\n");
    write(dir.path(), "top.ts", "a\n");
    drop(git(dir.path(), &["add", "."]));
    let out = commit(dir.path(), "feat: a");
    assert!(out.status.success(), "{}", text(&out.stderr));
    let args = read(dir.path(), "args.log");
    assert!(
        args.contains("COMMIT_EDITMSG") && args.contains("message"),
        "{args}"
    );
    assert!(args.contains("prepare-commit-msg hi"), "{args}");
    let root = read(dir.path(), "root.log");
    assert!(root.contains("pkg\n") || root.contains("pkg\r\n"), "{root}");
    assert!(
        root.contains("src/a.ts") && !root.contains("top.ts"),
        "{root}"
    );
}

#[test]
fn pre_push_gets_pushed_files_and_stdin() {
    let remote = tempfile::tempdir().unwrap();
    drop(git(remote.path(), &["init", "-q", "--bare"]));
    let dir = repo(
        "[hooks.pre-push]\ncommands = [{ run = \"echo {push_files} > push.log; cat > refs.log\", glob = \"*.ts\" }]\n",
    );
    drop(git(
        dir.path(),
        &["remote", "add", "origin", &remote.path().to_string_lossy()],
    ));
    drop(git(dir.path(), &["push", "-q", "origin", "main"]));
    install(dir.path());
    write(dir.path(), "a.ts", "a\n");
    write(dir.path(), "b.md", "b\n");
    drop(git(dir.path(), &["add", "."]));
    drop(git(dir.path(), &["commit", "-q", "-m", "feat: a"]));
    drop(git(dir.path(), &["push", "-q", "origin", "main"]));
    let pushed = read(dir.path(), "push.log");
    assert_eq!(pushed.trim(), "a.ts", "{pushed}");
    assert!(
        read(dir.path(), "refs.log").contains("refs/heads/main"),
        "stdin forwarded"
    );
}

#[test]
fn post_checkout_and_post_merge_get_changed_files() {
    let dir = repo(
        "[hooks.post-checkout]\ncommands = [{ run = \"echo {files} > checkout.log\" }]\n[hooks.post-merge]\ncommands = [{ run = \"echo {files} > merge.log\" }]\n",
    );
    install(dir.path());
    drop(git(dir.path(), &["checkout", "-q", "-b", "feature"]));
    write(dir.path(), "feature.txt", "f\n");
    drop(git(dir.path(), &["add", "feature.txt"]));
    drop(git(dir.path(), &["commit", "-q", "-m", "feat: f"]));
    drop(git(dir.path(), &["checkout", "-q", "main"]));
    assert_eq!(
        read(dir.path(), "checkout.log").trim(),
        "",
        "file removed on main is not listed"
    );
    drop(git(dir.path(), &["checkout", "-q", "feature"]));
    assert_eq!(
        read(dir.path(), "checkout.log").trim(),
        "feature.txt",
        "changed file listed"
    );
    drop(git(dir.path(), &["checkout", "-q", "main"]));
    drop(git(dir.path(), &["merge", "-q", "--ff-only", "feature"]));
    assert_eq!(
        read(dir.path(), "merge.log").trim(),
        "feature.txt",
        "merged file listed"
    );
}

#[test]
fn works_in_worktrees_and_with_core_hooks_path() {
    let dir =
        repo("[hooks.pre-commit]\ncommands = [{ run = \"echo {staged_files} > staged.log\" }]\n");
    install(dir.path());
    let tree = tempfile::tempdir().unwrap();
    let path = tree.path().join("wt");
    drop(git(
        dir.path(),
        &["worktree", "add", "-q", &path.to_string_lossy(), "-b", "wt"],
    ));
    write(&path, "w.txt", "w\n");
    drop(git(&path, &["add", "w.txt"]));
    let out = commit(&path, "feat: w");
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(
        read(&path, "staged.log").trim(),
        "w.txt",
        "hook ran in the worktree"
    );
    let listed = text(&rasp(&path, &["hooks", "list"]).stdout);
    assert!(listed.contains("installed"), "{listed}");

    let custom = repo("[hooks.pre-commit]\ncommands = [{ run = \"touch ran.log\" }]\n");
    drop(git(
        custom.path(),
        &["config", "core.hooksPath", ".githooks"],
    ));
    let out = rasp(custom.path(), &["hooks", "install"]);
    assert!(
        text(&out.stdout).contains("core.hooksPath"),
        "{}",
        text(&out.stdout)
    );
    assert!(
        read(custom.path(), ".githooks/pre-commit").contains("rasp-managed-hook"),
        "custom dir"
    );
    write(custom.path(), "a.txt", "a\n");
    drop(git(custom.path(), &["add", "a.txt"]));
    assert!(commit(custom.path(), "feat: a").status.success(), "commit");
    assert!(
        custom.path().join("ran.log").exists(),
        "hook ran from core.hooksPath"
    );
}

#[test]
fn manual_run_with_all_files_and_skip_conditions() {
    let dir = repo(
        "[hooks.pre-commit]\ncommands = [{ name = \"all\", run = \"echo {files} > all.log\" }, { name = \"merge-only\", run = \"touch merge.log\", skip = [\"merge\", \"rebase\"] }]\n",
    );
    write(dir.path(), "a.txt", "a\n");
    drop(git(dir.path(), &["add", "a.txt"]));
    drop(git(dir.path(), &["commit", "-q", "-m", "base"]));
    let out = rasp(dir.path(), &["hooks", "run", "--all-files", "pre-commit"]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let all = read(dir.path(), "all.log");
    assert!(all.contains("a.txt") && all.contains("rasp.toml"), "{all}");
    assert!(dir.path().join("merge.log").exists(), "not merging");
    std::fs::remove_file(dir.path().join("merge.log")).unwrap();
    let head = git(dir.path(), &["rev-parse", "HEAD"]);
    std::fs::write(dir.path().join(".git/MERGE_HEAD"), head).unwrap();
    let out = rasp(dir.path(), &["hooks", "run", "pre-commit"]);
    assert!(
        text(&out.stderr).contains("merge in progress"),
        "{}",
        text(&out.stderr)
    );
    assert!(
        !dir.path().join("merge.log").exists(),
        "skipped during merge"
    );
    let none = rasp(dir.path(), &["hooks", "run", "post-commit"]);
    assert_eq!(none.status.code(), Some(0), "unconfigured hook is a no-op");
    assert!(none.stderr.is_empty(), "{}", text(&none.stderr));
}

fn migrate(dir: &Path, extra: &[&str]) -> (String, String) {
    let mut args = vec!["hooks", "migrate"];
    args.extend(extra);
    let out = rasp(dir, &args);
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}{}",
        text(&out.stdout),
        text(&out.stderr)
    );
    (text(&out.stdout), text(&out.stderr))
}

fn hooks_of(dir: &Path) -> toml::Table {
    read(dir, "rasp.toml").parse::<toml::Table>().unwrap()["hooks"]
        .as_table()
        .unwrap()
        .clone()
}

#[test]
fn migrates_husky_with_lint_staged_and_commitlint() {
    let dir = tempfile::tempdir().unwrap();
    init(dir.path());
    write(
        dir.path(),
        "package.json",
        r#"{
  "name": "app",
  "scripts": { "prepare": "husky", "test": "vitest" },
  "lint-staged": {
    "*.{js,ts}": ["eslint --fix", "prettier --write"],
    "*.css": "stylelint --fix"
  }
}
"#,
    );
    write(dir.path(), ".husky/pre-commit", "npx lint-staged\n");
    write(
        dir.path(),
        ".husky/commit-msg",
        "npx --no -- commitlint --edit $1\n",
    );
    write(
        dir.path(),
        ".husky/pre-push",
        "#!/usr/bin/env sh\n. \"$(dirname -- \"$0\")/_/husky.sh\"\n\nnpm test && cargo test\n",
    );
    write(
        dir.path(),
        ".husky/post-merge",
        "if [ -f package.json ]; then\n  npm install\nfi\n",
    );
    drop(git(dir.path(), &["config", "core.hooksPath", ".husky/_"]));
    let (dry, _) = migrate(dir.path(), &["--dry-run"]);
    assert!(dry.contains("[[hooks.pre-commit.commands]]"), "{dry}");
    assert!(
        !dir.path().join("rasp.toml").exists(),
        "dry run writes nothing"
    );
    let (out, _) = migrate(dir.path(), &["--remove-sources"]);
    assert!(out.contains("imported lint-staged, .husky"), "{out}");
    let hooks = hooks_of(dir.path());
    let pre_commit = hooks["pre-commit"]["commands"].as_array().unwrap();
    let runs: Vec<&str> = pre_commit
        .iter()
        .map(|c| c["run"].as_str().unwrap())
        .collect();
    assert_eq!(
        runs,
        [
            "rasp lint --fix {staged_files}",
            "rasp fmt {staged_files}",
            "stylelint --fix {staged_files}"
        ],
        "{hooks:?}"
    );
    assert_eq!(
        pre_commit[0]["glob"].as_array().unwrap()[0].as_str(),
        Some("*.{js,ts}"),
        "glob"
    );
    assert_eq!(
        hooks["commit-msg"]["conventional"].as_bool(),
        Some(true),
        "commitlint"
    );
    let push: Vec<&str> = hooks["pre-push"]["commands"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["run"].as_str().unwrap())
        .collect();
    assert_eq!(push, ["npm test", "cargo test"], "split chain");
    let merge = hooks["post-merge"]["commands"][0]["run"].as_str().unwrap();
    assert!(merge.starts_with("if [ -f package.json ]"), "{merge}");
    assert!(!dir.path().join(".husky").exists(), "husky removed");
    let package: serde_json::Value =
        serde_json::from_str(&read(dir.path(), "package.json")).unwrap();
    assert!(
        package.get("lint-staged").is_none(),
        "lint-staged key removed"
    );
    assert!(
        package["scripts"].get("prepare").is_none(),
        "prepare removed"
    );
    assert_eq!(package["scripts"]["test"], "vitest", "other scripts kept");
    assert!(
        git_in(dir.path(), &["config", "--get", "core.hooksPath"])
            .stdout
            .is_empty(),
        "unset"
    );
    install(dir.path());
}

#[test]
fn migrates_lefthook() {
    let dir = tempfile::tempdir().unwrap();
    init(dir.path());
    write(dir.path(), "rasp.toml", "preset = \"strict\"\n");
    write(
        dir.path(),
        "lefthook.yml",
        r#"
pre-commit:
  parallel: true
  commands:
    lint:
      priority: 2
      glob: "*.{js,ts}"
      run: npx eslint --fix {staged_files}
      stage_fixed: true
    types:
      priority: 1
      root: "apps/web/"
      glob: "*.ts"
      exclude: ["*.d.ts"]
      run: tsc --noEmit
      env:
        NODE_ENV: test
      skip:
        - merge
        - rebase
  scripts:
    "check.sh":
      runner: bash
commit-msg:
  commands:
    lint-msg:
      run: npx commitlint --edit {1}
pre-push:
  piped: true
  jobs:
    - name: test
      run: cargo test
      exclude: '\.md$'
"#,
    );
    let (out, _) = migrate(dir.path(), &[]);
    assert!(out.contains("imported lefthook.yml"), "{out}");
    assert!(out.contains("keep that directory"), "{out}");
    let config = read(dir.path(), "rasp.toml");
    assert!(
        config.starts_with("preset = \"strict\"\n"),
        "existing config kept: {config}"
    );
    let hooks = hooks_of(dir.path());
    let pre = &hooks["pre-commit"];
    assert_eq!(pre["parallel"].as_bool(), Some(true), "parallel");
    let commands = pre["commands"].as_array().unwrap();
    assert_eq!(
        commands[0]["name"].as_str(),
        Some("types"),
        "priority order"
    );
    assert_eq!(commands[0]["root"].as_str(), Some("apps/web/"), "root");
    assert_eq!(commands[0]["env"]["NODE_ENV"].as_str(), Some("test"), "env");
    assert_eq!(commands[0]["skip"].as_array().unwrap().len(), 2, "skip");
    assert_eq!(
        commands[0]["exclude"].as_array().unwrap()[0].as_str(),
        Some("*.d.ts"),
        "exclude"
    );
    assert_eq!(
        commands[1]["run"].as_str(),
        Some("rasp lint --fix {staged_files}"),
        "mapped"
    );
    assert_eq!(
        commands[2]["run"].as_str(),
        Some("bash .lefthook/pre-commit/check.sh {0}"),
        "script"
    );
    assert_eq!(
        hooks["commit-msg"]["conventional"].as_bool(),
        Some(true),
        "commitlint"
    );
    let push = &hooks["pre-push"];
    assert_eq!(
        push["commands"][0]["exclude_regex"].as_str(),
        Some(r"\.md$"),
        "regex exclude"
    );
    assert!(
        push.get("fail_fast").is_none(),
        "piped keeps the fail fast default"
    );
    let again = rasp(dir.path(), &["hooks", "migrate"]);
    assert_eq!(again.status.code(), Some(2), "refuses to overwrite hooks");
    let listed = rasp(dir.path(), &["hooks", "list"]);
    assert_eq!(listed.status.code(), Some(0), "{}", text(&listed.stderr));
}

#[test]
fn migrates_pre_commit_config() {
    let dir = tempfile::tempdir().unwrap();
    init(dir.path());
    write(
        dir.path(),
        ".pre-commit-config.yaml",
        "
default_stages: [pre-commit]
exclude: '^vendor/'
repos:
  - repo: https://github.com/astral-sh/ruff-pre-commit
    rev: v0.6.0
    hooks:
      - id: ruff
        args: [--fix]
      - id: ruff-format
  - repo: https://github.com/pre-commit/pre-commit-hooks
    rev: v4.6.0
    hooks:
      - id: trailing-whitespace
      - id: end-of-file-fixer
      - id: check-yaml
  - repo: https://github.com/pre-commit/mirrors-prettier
    rev: v3.1.0
    hooks:
      - id: prettier
        types_or: [javascript, ts]
  - repo: https://github.com/compilerla/conventional-pre-commit
    rev: v3.4.0
    hooks:
      - id: conventional-pre-commit
        stages: [commit-msg]
  - repo: local
    hooks:
      - id: mypy
        name: mypy
        entry: mypy --strict
        language: system
        types: [python]
        files: '^src/'
      - id: unit
        entry: pytest -q
        language: system
        pass_filenames: false
        stages: [pre-push]
  - repo: meta
    hooks:
      - id: check-hooks-apply
",
    );
    let (out, _) = migrate(dir.path(), &["--remove-sources"]);
    assert!(out.contains("meta hook"), "{out}");
    let hooks = hooks_of(dir.path());
    let pre: Vec<(String, String)> = hooks["pre-commit"]["commands"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            (
                c["name"].as_str().unwrap().to_owned(),
                c["run"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    let find = |id: &str| {
        pre.iter()
            .find(|(n, _)| n == id)
            .map(|(_, r)| r.clone())
            .unwrap()
    };
    assert_eq!(find("ruff"), "rasp lint --fix {files}", "ruff");
    assert_eq!(find("ruff-format"), "rasp fmt {files}", "ruff format");
    assert_eq!(
        find("trailing-whitespace"),
        "rasp check --fix --rule trailing-whitespace {files}",
        "ws"
    );
    assert_eq!(
        find("end-of-file-fixer"),
        "rasp check --fix --rule final-newline {files}",
        "eof"
    );
    assert_eq!(
        find("check-yaml"),
        "pre-commit run check-yaml --hook-stage pre-commit --files {files}",
        "kept"
    );
    assert_eq!(find("prettier"), "rasp fmt {files}", "prettier");
    assert_eq!(find("mypy"), "mypy --strict {files}", "local");
    let commands = hooks["pre-commit"]["commands"].as_array().unwrap();
    let mypy = commands
        .iter()
        .find(|c| c["name"].as_str() == Some("mypy"))
        .unwrap();
    assert_eq!(mypy["regex"].as_str(), Some("^src/"), "files regex");
    assert_eq!(
        mypy["exclude_regex"].as_str(),
        Some("^vendor/"),
        "global exclude"
    );
    assert_eq!(mypy["glob"].as_array().unwrap().len(), 2, "python types");
    let prettier = commands
        .iter()
        .find(|c| c["name"].as_str() == Some("prettier"))
        .unwrap();
    assert_eq!(prettier["glob"].as_array().unwrap().len(), 6, "types_or");
    assert_eq!(
        hooks["commit-msg"]["conventional"].as_bool(),
        Some(true),
        "conventional"
    );
    assert_eq!(
        hooks["pre-push"]["commands"][0]["run"].as_str(),
        Some("pytest -q"),
        "no filenames"
    );
    assert!(
        out.contains("still run through pre-commit: `check-yaml`"),
        "{out}"
    );
    assert!(dir.path().join(".pre-commit-config.yaml").exists(), "{out}");
}

#[test]
fn migrates_simple_git_hooks_and_standalone_lint_staged() {
    let dir = tempfile::tempdir().unwrap();
    init(dir.path());
    write(
        dir.path(),
        "package.json",
        "{\n  \"simple-git-hooks\": {\n    \"pre-commit\": \"pnpm lint-staged\",\n    \"pre-push\": \"pnpm exec biome ci\",\n    \"preserveUnused\": true\n  }\n}\n",
    );
    write(
        dir.path(),
        ".lintstagedrc.yaml",
        "\"*.py\": ruff check --fix\n\"*.md\":\n  - typos\n",
    );
    let (out, _) = migrate(dir.path(), &["--remove-sources"]);
    assert!(out.contains("simple-git-hooks"), "{out}");
    let hooks = hooks_of(dir.path());
    let pre: Vec<&str> = hooks["pre-commit"]["commands"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["run"].as_str().unwrap())
        .collect();
    assert_eq!(
        pre,
        [
            "rasp lint --fix {staged_files}",
            "rasp spell {staged_files}"
        ],
        "{hooks:?}"
    );
    assert_eq!(
        hooks["pre-push"]["commands"][0]["run"].as_str(),
        Some("rasp lint && rasp fmt --check"),
        "biome ci"
    );
    assert!(
        !dir.path().join(".lintstagedrc.yaml").exists(),
        "lintstagedrc removed"
    );
    assert!(
        !read(dir.path(), "package.json").contains("simple-git-hooks"),
        "key removed"
    );

    let solo = tempfile::tempdir().unwrap();
    init(solo.path());
    write(
        solo.path(),
        ".lintstagedrc.json",
        "{ \"*.ts\": \"prettier --write\" }",
    );
    drop(migrate(solo.path(), &[]));
    assert_eq!(
        hooks_of(solo.path())["pre-commit"]["commands"][0]["run"].as_str(),
        Some("rasp fmt {staged_files}"),
        "lint-staged alone becomes a pre-commit hook"
    );
    let empty = tempfile::tempdir().unwrap();
    init(empty.path());
    let (out, _) = migrate(empty.path(), &[]);
    assert!(out.contains("nothing to migrate"), "{out}");
}

#[test]
fn migrate_names_a_found_source_that_has_nothing_to_import() {
    let dir = tempfile::tempdir().unwrap();
    init(dir.path());
    write(dir.path(), ".husky/pre-commit", "npx lint-staged\n");
    let (out, err) = migrate(dir.path(), &[]);
    let (said, took) = out.split_once('\n').unwrap();
    assert_eq!(
        said,
        "nothing to migrate: .husky has no command rasp can import"
    );
    assert!(took.starts_with("Found nothing to migrate in "), "{out}");
    assert!(
        err.contains("note: lint-staged is called but no lint-staged config was found"),
        "{err}"
    );
    assert!(!dir.path().join("rasp.toml").exists(), "nothing written");
}

#[cfg(unix)]
fn commit_without_rasp_on_path(dir: &Path, message: &str, rasp_bin: bool) -> Output {
    let mut command = Command::new("git");
    _ = command
        .args(["commit", "-q", "-m", message])
        .current_dir(dir)
        .env("PATH", "/usr/bin:/bin")
        .env_remove("RASP_SKIP_HOOKS")
        .env_remove("GIT_DIR")
        .env_remove("GIT_INDEX_FILE");
    if rasp_bin {
        _ = command.env("RASP_BIN", bin());
    } else {
        _ = command.env_remove("RASP_BIN");
    }
    command.output().unwrap()
}

#[cfg(unix)]
#[test]
fn hook_commands_find_rasp_when_it_is_not_on_path() {
    let dir = repo(
        "[hooks.pre-commit]\ncommands = [{ name = \"fmt\", run = \"rasp fmt {staged_files}\", glob = \"*.json\" }]\n",
    );
    install(dir.path());
    for (file, rasp_bin) in [("a.json", true), ("b.json", false)] {
        write(dir.path(), file, "{\"a\":1,\n\"b\":[1,2]}\n");
        drop(git(dir.path(), &["add", file]));
        let out = commit_without_rasp_on_path(dir.path(), "feat: json", rasp_bin);
        assert!(
            out.status.success(),
            "RASP_BIN set: {rasp_bin}\n{}",
            text(&out.stderr)
        );
        assert_eq!(
            committed(dir.path(), file),
            "{ \"a\": 1, \"b\": [1, 2] }\n",
            "RASP_BIN set: {rasp_bin}"
        );
    }
}

#[test]
fn unstaged_edits_next_to_fixed_lines_stay_and_the_next_commit_passes() {
    let dir = repo(
        "[hooks.pre-commit]\ncommands = [{ name = \"fmt\", run = \"rasp fmt {staged_files}\", glob = \"*.json\" }]\n",
    );
    write(dir.path(), "a.json", "{ \"a\": 1 }\n");
    drop(git(dir.path(), &["add", "a.json"]));
    drop(git(dir.path(), &["commit", "-q", "-m", "base"]));
    install(dir.path());
    write(dir.path(), "a.json", "{\"a\":1,\n\"b\":2}\n");
    drop(git(dir.path(), &["add", "a.json"]));
    let mine = "{\"a\":1,\n\"b\":2}\n// unstaged note\n";
    write(dir.path(), "a.json", mine);
    let out = commit(dir.path(), "feat: b");
    let stderr = text(&out.stderr);
    assert!(!out.status.success(), "{stderr}");
    assert!(
        stderr.contains(
            "changed lines on or right next to your unstaged edits; a.json is as you left it"
        ),
        "{stderr}"
    );
    assert_eq!(read(dir.path(), "a.json"), mine);
    let again = commit(dir.path(), "feat: b");
    assert!(again.status.success(), "{}", text(&again.stderr));
    assert_eq!(committed(dir.path(), "a.json"), "{ \"a\": 1, \"b\": 2 }\n");
    assert_eq!(read(dir.path(), "a.json"), mine);
}

#[test]
fn files_left_by_a_stopped_hook_run_are_named_and_kept() {
    let dir = repo("[hooks.pre-commit]\ncommands = [{ run = \"true\" }]\n");
    write(dir.path(), ".git/rasp-unstaged/a.txt", "mine\n");
    let out = rasp(dir.path(), &["hooks", "run", "pre-commit"]);
    let stderr = text(&out.stderr);
    assert!(!out.status.success(), "{stderr}");
    assert!(stderr.contains("rasp-unstaged"), "{stderr}");
    assert_eq!(read(dir.path(), ".git/rasp-unstaged/a.txt"), "mine\n");
}

#[test]
fn migrate_mentions_pre_commit_scripts_only_when_installed() {
    let dir = tempfile::tempdir().unwrap();
    init(dir.path());
    write(
        dir.path(),
        ".pre-commit-config.yaml",
        "repos:\n  - repo: local\n    hooks:\n      - id: test\n        name: test\n        entry: make test\n        language: system\n",
    );
    let note = "pre-commit wrote scripts into the git hooks directory";
    let (_, stderr) = migrate(dir.path(), &["--dry-run"]);
    assert!(!stderr.contains(note), "{stderr}");
    write(
        dir.path(),
        ".git/hooks/pre-commit",
        "#!/usr/bin/env bash\n# File generated by pre-commit: https://pre-commit.com\n# ID: 138fd403232d2ddd5efb44317e38bf03\n",
    );
    let (_, stderr) = migrate(dir.path(), &["--dry-run"]);
    assert!(stderr.contains(note), "{stderr}");
}

#[cfg(unix)]
fn stub(dir: &Path, name: &str, body: &str) {
    use std::os::unix::fs::PermissionsExt as _;
    let path = dir.join(name);
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

#[cfg(unix)]
#[test]
fn a_tool_earlier_on_path_still_wins_over_the_rasp_directory() {
    let rasp_dir = tempfile::tempdir().unwrap();
    let rasp_copy = rasp_dir.path().join("rasp");
    if std::fs::hard_link(bin(), &rasp_copy).is_err() {
        let _copied = std::fs::copy(bin(), &rasp_copy).unwrap();
    }
    stub(rasp_dir.path(), "node", "echo node-next-to-rasp");
    let earlier = tempfile::tempdir().unwrap();
    stub(earlier.path(), "node", "echo node-from-path");
    let dir = repo(
        "[hooks.pre-commit]\ncommands = [{ name = \"tools\", run = \"node > tools.log; rasp --version >> tools.log\" }]\n",
    );
    let installed = Command::new(&rasp_copy)
        .args(["hooks", "install"])
        .current_dir(dir.path())
        .env_remove("RASP_BIN")
        .output()
        .unwrap();
    assert!(installed.status.success(), "{}", text(&installed.stderr));
    write(dir.path(), "a.txt", "a\n");
    drop(git(dir.path(), &["add", "a.txt"]));
    let path = format!("{}:/usr/bin:/bin", earlier.path().display());
    let out = Command::new("git")
        .args(["commit", "-q", "-m", "feat: a"])
        .current_dir(dir.path())
        .env("PATH", path)
        .env_remove("RASP_BIN")
        .env_remove("RASP_SKIP_HOOKS")
        .env_remove("GIT_DIR")
        .env_remove("GIT_INDEX_FILE")
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
    let log = read(dir.path(), "tools.log");
    let mut lines = log.lines();
    assert_eq!(lines.next(), Some("node-from-path"), "{log}");
    assert!(
        lines.next().is_some_and(|line| line.starts_with("rasp ")),
        "{log}"
    );
}

#[test]
fn hooks_list_prints_an_unnamed_command_once() {
    let dir = repo(
        "[hooks.pre-commit]\ncommands = [{ run = \"echo one\" }, { name = \"two\", run = \"echo 2\" }]\n",
    );
    let listed = text(&rasp(dir.path(), &["hooks", "list"]).stdout);
    assert!(listed.contains("\n  echo one\n"), "{listed}");
    assert!(!listed.contains("echo one: echo one"), "{listed}");
    assert!(listed.contains("\n  two: echo 2\n"), "{listed}");
}
