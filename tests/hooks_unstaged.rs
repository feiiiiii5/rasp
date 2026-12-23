use std::path::Path;
use std::process::{Command, Output};

const LINES: usize = 12;

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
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
    String::from_utf8(out.stdout).unwrap()
}

fn hook(dir: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["hooks", "run", "pre-commit"])
        .current_dir(dir)
        .env("RASP_BIN", env!("CARGO_BIN_EXE_rasp"))
        .env("NO_COLOR", "1")
        .env_remove("RASP_SKIP_HOOKS")
        .env_remove("GIT_DIR")
        .env_remove("GIT_INDEX_FILE")
        .output()
        .unwrap()
}

fn project(run: &str, settings: &[(&str, &str)], attributes: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    drop(git(dir.path(), &["init", "-q", "-b", "main"]));
    for (key, value) in [
        ("user.email", "dev@example.com"),
        ("user.name", "dev"),
        ("commit.gpgsign", "false"),
        ("core.autocrlf", "false"),
        ("core.safecrlf", "false"),
    ]
    .iter()
    .chain(settings)
    {
        drop(git(dir.path(), &["config", key, value]));
    }
    std::fs::write(dir.path().join(".gitattributes"), attributes).unwrap();
    std::fs::write(
        dir.path().join("rasp.toml"),
        format!("[[hooks.pre-commit.commands]]\nrun = '{run}'\n"),
    )
    .unwrap();
    dir
}

fn lines() -> String {
    (1..=LINES)
        .flat_map(|n| ["line ".to_owned(), n.to_string(), "\n".to_owned()])
        .collect()
}

fn put(dir: &Path, file: &str, text: &str) {
    std::fs::write(dir.join(file), text).unwrap();
}

fn get(dir: &Path, file: &str) -> String {
    std::fs::read_to_string(dir.join(file)).unwrap()
}

fn commit_all(dir: &Path) {
    drop(git(dir, &["add", "-A"]));
    drop(git(dir, &["commit", "-q", "--no-verify", "-m", "base"]));
}

fn stage(dir: &Path, file: &str) {
    drop(git(dir, &["--literal-pathspecs", "add", "--", file]));
}

fn nothing_left(dir: &Path) {
    let left: Vec<String> = std::fs::read_dir(dir.join(".git"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.starts_with("rasp"))
        .collect();
    assert!(left.is_empty(), "left in the git directory: {left:?}");
}

const STRIP: (&str, &str) = ("filter.strip.clean", "sed /^output/d");
const SHORT: (&str, &str) = ("diff.short.textconv", "head -n 1");

#[test]
fn a_hook_that_changes_nothing_leaves_every_byte_of_unstaged_work() {
    let cases = [
        ("textconv", vec![SHORT], "*.txt diff=short\n", "\n"),
        ("clean filter", vec![STRIP], "*.txt filter=strip\n", "\n"),
        (
            "both",
            vec![STRIP, SHORT],
            "*.txt filter=strip diff=short\n",
            "\n",
        ),
        ("no context", vec![("diff.context", "0")], "", "\n"),
        ("crlf", vec![], "* text=auto\n", "\r\n"),
        ("lf in a crlf file", vec![], "*.txt text eol=crlf\n", "\n"),
    ];
    for (name, settings, attributes, end) in cases {
        let dir = project("true", &settings, attributes);
        let dir = dir.path();
        let write = |text: &str| put(dir, "a.txt", &text.replace('\n', end));
        let base = format!("{}output 1\n", lines());
        write(&base);
        commit_all(dir);
        let staged = base.replace("line 3\n", "line three\n");
        write(&staged);
        stage(dir, "a.txt");
        write(&staged.replace("line 9\n", "line nine\n"));
        let before = get(dir, "a.txt");
        let index = git(dir, &["ls-files", "-s"]);
        let out = hook(dir);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(0), "{name}: {stderr}");
        assert_eq!(get(dir, "a.txt"), before, "{name}");
        assert_eq!(git(dir, &["ls-files", "-s"]), index, "{name}");
        nothing_left(dir);
    }
}

#[test]
fn fixes_join_unstaged_work_that_a_filter_hides_from_git() {
    let dir = project(
        "\"$RASP_BIN\" check --fix --rule trailing-whitespace {staged_files}",
        &[STRIP, SHORT],
        "*.txt filter=strip diff=short\n",
    );
    let dir = dir.path();
    let base = format!("{}output 1\n", lines());
    put(dir, "a.txt", &base);
    commit_all(dir);
    let staged = base.replace("line 2\n", "line two  \n");
    put(dir, "a.txt", &staged);
    stage(dir, "a.txt");
    put(
        dir,
        "a.txt",
        &staged
            .replace("line 7\n", "line seven\n")
            .replace("output 1", "output 2"),
    );
    let out = hook(dir);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "{stderr}");
    let fixed = lines().replace("line 2\n", "line two\n");
    assert_eq!(git(dir, &["show", ":a.txt"]), fixed);
    assert_eq!(
        get(dir, "a.txt"),
        format!("{fixed}output 2\n").replace("line 7\n", "line seven\n")
    );
    nothing_left(dir);
}

#[test]
fn a_file_name_with_brackets_does_not_stage_its_neighbour() {
    let dir = project(
        "\"$RASP_BIN\" check --fix --rule trailing-whitespace {staged_files}",
        &[],
        "",
    );
    let dir = dir.path();
    put(dir, "[id].txt", &lines());
    put(dir, "i.txt", &lines());
    commit_all(dir);
    put(
        dir,
        "[id].txt",
        &lines().replace("line 2\n", "line two  \n"),
    );
    stage(dir, "[id].txt");
    put(dir, "i.txt", "not ready\n");
    let out = hook(dir);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "{stderr}");
    assert_eq!(git(dir, &["show", ":i.txt"]), lines());
    assert_eq!(
        git(dir, &["show", ":./[id].txt"]),
        lines().replace("line 2\n", "line two\n")
    );
    assert_eq!(get(dir, "i.txt"), "not ready\n");
}

#[test]
fn unstaged_work_next_to_a_fix_stays_as_it_was() {
    let dir = project(
        "\"$RASP_BIN\" check --fix --rule trailing-whitespace {staged_files}",
        &[],
        "",
    );
    let dir = dir.path();
    put(dir, "a.txt", &lines());
    commit_all(dir);
    put(dir, "a.txt", &lines().replace("line 2\n", "line two  \n"));
    stage(dir, "a.txt");
    let mine = lines().replace("line 2\n", "line two  and more\n");
    put(dir, "a.txt", &mine);
    let out = hook(dir);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{stderr}");
    assert!(
        stderr.contains("a.txt is as you left it"),
        "says what happened: {stderr}"
    );
    assert_eq!(get(dir, "a.txt"), mine);
    assert_eq!(
        git(dir, &["show", ":a.txt"]),
        lines().replace("line 2\n", "line two\n")
    );
    nothing_left(dir);
    let again = hook(dir);
    let stderr = String::from_utf8_lossy(&again.stderr);
    assert_eq!(again.status.code(), Some(0), "{stderr}");
    assert_eq!(get(dir, "a.txt"), mine);
}

#[test]
fn a_file_deleted_after_staging_stays_deleted() {
    let dir = project("true", &[], "");
    let dir = dir.path();
    put(dir, "a.txt", &lines());
    commit_all(dir);
    put(dir, "a.txt", "new\n");
    stage(dir, "a.txt");
    std::fs::remove_file(dir.join("a.txt")).unwrap();
    let out = hook(dir);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "{stderr}");
    assert!(!dir.join("a.txt").exists());
    assert_eq!(git(dir, &["show", ":a.txt"]), "new\n");
}

#[test]
fn unstaged_work_comes_back_when_the_fixes_cannot_be_staged() {
    let dir = project(
        "\"$RASP_BIN\" check --fix --rule trailing-whitespace {staged_files} && : > .git/index.lock",
        &[],
        "",
    );
    let dir = dir.path();
    put(dir, "a.txt", &lines());
    put(dir, "b.txt", &lines());
    commit_all(dir);
    let staged = lines().replace("line 2\n", "line two  \n");
    put(dir, "a.txt", &staged);
    put(dir, "b.txt", &staged);
    stage(dir, "a.txt");
    stage(dir, "b.txt");
    put(dir, "a.txt", &staged.replace("line 9\n", "line nine\n"));
    let out = hook(dir);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "{stderr}");
    assert!(stderr.contains("index.lock"), "{stderr}");
    let fixed = lines().replace("line 2\n", "line two\n");
    assert_eq!(
        get(dir, "a.txt"),
        fixed.replace("line 9\n", "line nine\n"),
        "{stderr}"
    );
    nothing_left(dir);
}
