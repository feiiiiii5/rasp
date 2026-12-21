use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime};

const TIMEOUT: Duration = Duration::from_secs(120);
const BIG_FILE: u64 = 200 * 1024 * 1024;
const MANY_FILES: usize = 100_000;

struct Cmd {
    name: &'static str,
    args: &'static [&'static str],
    warns: bool,
    online: bool,
}

const fn cmd(name: &'static str, args: &'static [&'static str]) -> Cmd {
    Cmd {
        name,
        args,
        warns: true,
        online: false,
    }
}

const COMMANDS: &[Cmd] = &[
    Cmd {
        warns: false,
        ..cmd("files", &["files"])
    },
    cmd("grep", &["grep", "needle"]),
    cmd("loc", &["loc"]),
    cmd("spell", &["spell"]),
    cmd("fmt --check", &["fmt", "--check"]),
    Cmd {
        online: true,
        ..cmd("lint", &["lint"])
    },
    cmd("check", &["check"]),
    cmd("i18n check", &["i18n", "check"]),
    cmd("doctor", &["doctor"]),
    cmd("deadcode", &["deadcode"]),
];

struct Case {
    name: &'static str,
    build: fn(&Path),
    skipped: &'static [(&'static str, &'static [&'static str])],
}

fn write(root: &Path, path: &str, bytes: &[u8]) {
    let path = root.join(path);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

fn git(root: &Path, args: &[&str]) {
    let status = Command::new("git")
        .args(args)
        .current_dir(root)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@example.com")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@example.com")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .unwrap();
    assert!(status.success(), "git {args:?}");
}

fn project(root: &Path) {
    write(
        root,
        "package.json",
        br#"{"name":"hostile","version":"1.0.0","main":"src/app.ts"}"#,
    );
    write(
        root,
        "src/app.ts",
        b"export const needle = 1;\nconsole.log(needle);\n",
    );
    write(root, "src/tool.py", b"needle = 1\nprint(needle)\n");
    write(root, "README.md", b"# Hostile\n\nA needle in a tree.\n");
    write(root, "locales/en.json", br#"{"greeting": "Hello"}"#);
    write(root, "locales/fr.json", br#"{"greeting": "Bonjour"}"#);
}

#[cfg(unix)]
fn link(target: &str, link: &Path, _: bool) {
    std::os::unix::fs::symlink(target, link).unwrap();
}

#[cfg(windows)]
fn link(target: &str, link: &Path, dir: bool) {
    if dir {
        std::os::windows::fs::symlink_dir(target, link).unwrap();
    } else {
        std::os::windows::fs::symlink_file(target, link).unwrap();
    }
}

fn symlinks(root: &Path) {
    project(root);
    link("b.ts", &root.join("src/a.ts"), false);
    link("a.ts", &root.join("src/b.ts"), false);
    link(".", &root.join("src/self"), true);
    link("..", &root.join("src/parent"), true);
    link("missing.ts", &root.join("src/dangling.ts"), false);
    link("nowhere", &root.join("src/dangling-dir"), true);
}

#[cfg(unix)]
fn unreadable(root: &Path) {
    use std::os::unix::fs::PermissionsExt;
    project(root);
    write(
        root,
        "src/app.ts",
        b"import { secret } from \"./secret\";\nexport const needle = secret;\n",
    );
    write(root, "src/secret.ts", b"export const secret = 1;\n");
    write(root, "locked/inner.ts", b"export const inner = 1;\n");
    std::fs::set_permissions(
        root.join("src/secret.ts"),
        std::fs::Permissions::from_mode(0o000),
    )
    .unwrap();
    std::fs::set_permissions(root.join("locked"), std::fs::Permissions::from_mode(0o000)).unwrap();
}

fn encodings(root: &Path) {
    project(root);
    write(
        root,
        "src/latin1.ts",
        b"export const name\xe9 = '\xe9t\xe9';\n",
    );
    write(root, "src/latin1.py", b"name = '\xff\xfe broken'\n");
    let mut utf16 = vec![0xff, 0xfe];
    for unit in "export const wide = 1;\r\n".encode_utf16() {
        utf16.extend_from_slice(&unit.to_le_bytes());
    }
    write(root, "src/utf16.ts", &utf16);
    let mut utf16_py = vec![0xfe, 0xff];
    for unit in "wide = 1\n".encode_utf16() {
        utf16_py.extend_from_slice(&unit.to_be_bytes());
    }
    write(root, "src/utf16.py", &utf16_py);
    write(
        root,
        "src/nul.ts",
        b"export const a = 1;\0\0\0\nexport const b = 2;\n",
    );
}

fn sizes(root: &Path) {
    project(root);
    write(root, "src/empty.ts", b"");
    write(root, "src/empty.py", b"");
    let file = std::fs::File::create(root.join("src/bundle.js")).unwrap();
    let line = b"var needle=1;\n";
    let mut writer = std::io::BufWriter::with_capacity(1 << 20, file);
    let mut written = 0;
    while written < BIG_FILE {
        std::io::Write::write_all(&mut writer, line).unwrap();
        written += line.len() as u64;
    }
    std::io::Write::flush(&mut writer).unwrap();
}

fn names(root: &Path) {
    project(root);
    write(root, "src/with space.ts", b"export const spaced = 1;\n");
    write(root, "src/ünïcødé.ts", b"export const unicode = 1;\n");
    write(root, "src/日本語.py", b"name = 1\n");
    write(root, "src/-rf.ts", b"export const dash = 1;\n");
    write(root, "src/--help.py", b"dash = 1\n");
    write(root, "-leading/inner.ts", b"export const leading = 1;\n");
}

#[cfg(unix)]
fn newline_names(root: &Path) {
    project(root);
    write(root, "src/new\nline.ts", b"export const newline = 1;\n");
    write(root, "src/new\nline.py", b"newline = 1\n");
    write(root, "new\nfolder/inner.md", b"# Newline\n");
}

fn repository(root: &Path) {
    project(root);
    git(root, &["init", "-q"]);
    write(
        root,
        ".gitmodules",
        b"[submodule \"vendor/lib\"]\n\tpath = vendor/lib\n\turl = https://example.com/lib.git\n",
    );
    std::fs::create_dir_all(root.join("vendor/lib")).unwrap();
    git(root, &["add", "-A"]);
    git(
        root,
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            "160000,1111111111111111111111111111111111111111,vendor/lib",
        ],
    );
    git(root, &["commit", "-q", "-m", "init"]);
    write(root, "nested/.git", b"gitdir: ../.git/modules/nested\n");
    write(root, "nested/inner.ts", b"export const nested = 1;\n");
    write(
        root,
        "worktree/.git",
        b"gitdir: /nonexistent/worktrees/gone\n",
    );
    write(root, "worktree/inner.py", b"nested = 1\n");
}

fn line_endings(root: &Path) {
    project(root);
    write(
        root,
        "src/crlf.ts",
        b"export const a = 1;\r\nexport const b = 2;\r\n",
    );
    write(
        root,
        "src/mixed.ts",
        b"export const a = 1;\r\nexport const b = 2;\nexport const c = 3;\r",
    );
    write(root, "src/crlf.py", b"a = 1\r\nb = 2\r\n");
    write(root, "src/mixed.py", b"a = 1\r\nb = 2\nc = 3\r");
    write(root, "docs/mixed.md", b"# Title\r\n\nText\r\nmore\n");
}

fn many(root: &Path) {
    project(root);
    let dir = root.join("many");
    std::fs::create_dir_all(&dir).unwrap();
    for index in 0..MANY_FILES {
        std::fs::write(dir.join(format!("f{index:06}.txt")), b"needle\n").unwrap();
    }
}

fn portable_cases() -> Vec<Case> {
    vec![
        Case {
            name: "encodings",
            build: encodings,
            skipped: &[],
        },
        Case {
            name: "sizes",
            build: sizes,
            skipped: &[("bundle.js", &["fmt --check", "lint", "doctor"])],
        },
        Case {
            name: "names",
            build: names,
            skipped: &[],
        },
        Case {
            name: "repository",
            build: repository,
            skipped: &[],
        },
        Case {
            name: "line endings",
            build: line_endings,
            skipped: &[],
        },
        Case {
            name: "100k files",
            build: many,
            skipped: &[],
        },
    ]
}

#[derive(PartialEq, Eq, Clone, Copy)]
struct Stamp {
    len: u64,
    modified: Option<SystemTime>,
    hash: u64,
}

fn hash(bytes: &[u8]) -> u64 {
    use std::hash::{Hash as _, Hasher as _};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut hasher);
    hasher.finish()
}

fn snapshot(root: &Path) -> BTreeMap<PathBuf, Stamp> {
    let mut found = BTreeMap::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name();
            if dir == root && (name == ".git" || name == ".rasp") {
                continue;
            }
            let Ok(meta) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.is_dir() {
                stack.push(path);
                continue;
            }
            let hash = if meta.is_file() && meta.len() <= 1 << 20 {
                std::fs::read(&path).map_or(0, |bytes| hash(&bytes))
            } else {
                0
            };
            _ = found.insert(
                path,
                Stamp {
                    len: meta.len(),
                    modified: meta.modified().ok(),
                    hash,
                },
            );
        }
    }
    found
}

struct Run {
    code: Option<i32>,
    output: String,
    timed_out: bool,
    elapsed: Duration,
}

fn tools_dir() -> PathBuf {
    std::env::var_os("RASP_TOOLS_DIR").map_or_else(
        || Path::new(env!("CARGO_TARGET_TMPDIR")).join("rasp-tools"),
        PathBuf::from,
    )
}

fn run(root: &Path, home: &Path, command: &Cmd) -> Run {
    let mut child = Command::new(env!("CARGO_BIN_EXE_rasp"));
    if !command.online {
        _ = child.env("RASP_OFFLINE", "1");
    }
    let mut child = child
        .args(command.args)
        .current_dir(root)
        .env("HOME", home)
        .env("USERPROFILE", home)
        .env("XDG_CACHE_HOME", home.join("cache"))
        .env("RASP_CACHE_DIR", home.join("rasp-cache"))
        .env("RASP_TOOLS_DIR", tools_dir())
        .env("NO_COLOR", "1")
        .env("GIT_CEILING_DIRECTORIES", root.parent().unwrap())
        .env_remove("CI")
        .env_remove("GITHUB_ACTIONS")
        .env_remove("RASP_HOME")
        .env_remove("RASP_NO_CACHE")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdout = child.stdout.take().unwrap();
    let mut stderr = child.stderr.take().unwrap();
    let out = std::thread::spawn(move || {
        let mut text = Vec::new();
        drop(stdout.read_to_end(&mut text));
        text
    });
    let err = std::thread::spawn(move || {
        let mut text = Vec::new();
        drop(stderr.read_to_end(&mut text));
        text
    });
    let started = Instant::now();
    let mut timed_out = false;
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if started.elapsed() > TIMEOUT {
            timed_out = true;
            drop(child.kill());
            break child.wait().unwrap();
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let elapsed = started.elapsed();
    let mut output = String::from_utf8_lossy(&out.join().unwrap()).into_owned();
    output.push_str(&String::from_utf8_lossy(&err.join().unwrap()));
    Run {
        code: status.code(),
        output,
        timed_out,
        elapsed,
    }
}

fn verdict(
    case: &Case,
    command: &Cmd,
    before: &BTreeMap<PathBuf, Stamp>,
    root: &Path,
    run: &Run,
) -> Vec<String> {
    let mut problems = Vec::new();
    if run.timed_out {
        problems.push(format!("timeout after {}s", TIMEOUT.as_secs()));
    }
    if run.code == Some(101) || run.output.contains("panicked at") {
        problems.push("panic".to_owned());
    }
    if run.code.is_none() && !run.timed_out {
        problems.push("killed by a signal".to_owned());
    }
    let after = snapshot(root);
    for (path, stamp) in before {
        match after.get(path) {
            Some(now) if now == stamp => {}
            Some(_) => problems.push(format!("modified {}", path.display())),
            None => problems.push(format!("removed {}", path.display())),
        }
    }
    for path in after.keys().filter(|path| !before.contains_key(*path)) {
        problems.push(format!("created {}", path.display()));
    }
    for (path, commands) in case.skipped {
        let expected = if commands.is_empty() {
            command.warns
        } else {
            commands.contains(&command.name)
        };
        if expected && !warned(&run.output, path) {
            problems.push(format!("no warning for {path}"));
        }
    }
    problems
}

fn warned(output: &str, path: &str) -> bool {
    let warning = |line: &str| {
        ["skipped", "denied", "Error reading"]
            .iter()
            .any(|word| line.contains(word))
    };
    let lines: Vec<&str> = output.lines().collect();
    lines.iter().enumerate().any(|(index, line)| {
        line.contains(path)
            && (warning(line) || lines.get(index + 1).is_some_and(|next| warning(next)))
    })
}

fn cell(run: &Run, problems: &[String]) -> String {
    if problems.is_empty() {
        return format!(
            "ok {}",
            run.code.map_or_else(|| "-".to_owned(), |c| c.to_string())
        );
    }
    problems
        .iter()
        .map(|p| p.split(' ').next().unwrap_or_default())
        .collect::<Vec<_>>()
        .join("+")
}

#[cfg(unix)]
fn restore(root: &Path) {
    use std::os::unix::fs::PermissionsExt;
    for path in ["src/secret.ts", "locked"] {
        let path = root.join(path);
        if std::fs::symlink_metadata(&path).is_ok() {
            drop(std::fs::set_permissions(
                &path,
                std::fs::Permissions::from_mode(0o755),
            ));
        }
    }
}

#[cfg(not(unix))]
fn restore(_: &Path) {}

static SERIAL: Mutex<()> = Mutex::new(());

fn survive(cases: Vec<Case>) {
    let _serial = SERIAL.lock().unwrap_or_else(PoisonError::into_inner);
    let mut matrix = String::new();
    let mut failures = String::new();
    let width = COMMANDS
        .iter()
        .map(|command| command.name.len())
        .max()
        .unwrap_or(8)
        + 2;
    _ = write!(matrix, "{:<14}", "case");
    for command in COMMANDS {
        _ = write!(matrix, "{:<width$}", command.name);
    }
    matrix.push_str("time\n");
    for case in cases {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("tree");
        let home = temp.path().join("home");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(&home).unwrap();
        (case.build)(&root);
        let before = snapshot(&root);
        _ = write!(matrix, "{:<14}", case.name);
        let started = Instant::now();
        for command in COMMANDS {
            let run = run(&root, &home, command);
            let problems = verdict(&case, command, &before, &root, &run);
            _ = write!(matrix, "{:<width$}", cell(&run, &problems));
            if !problems.is_empty() {
                let shown: String = run.output.chars().take(2000).collect();
                _ = writeln!(
                    failures,
                    "=== {} / {} ({:.1}s, exit {:?}): {}\n{shown}",
                    case.name,
                    command.name,
                    run.elapsed.as_secs_f64(),
                    run.code,
                    problems.join(", ")
                );
            }
        }
        _ = writeln!(matrix, "{:.0}s", started.elapsed().as_secs_f64());
        restore(&root);
    }
    println!("{matrix}");
    assert!(failures.is_empty(), "{matrix}\n{failures}");
}

#[test]
fn every_command_survives_every_hostile_tree() {
    survive(portable_cases());
}

#[test]
fn every_command_survives_symlink_loops_and_dangling_links() {
    survive(vec![Case {
        name: "symlinks",
        build: symlinks,
        skipped: &[],
    }]);
}

#[cfg(unix)]
#[test]
fn every_command_warns_about_unreadable_paths_on_unix_only_as_windows_has_no_mode_bits() {
    survive(vec![Case {
        name: "unreadable",
        build: unreadable,
        skipped: &[("secret.ts", &[]), ("locked", &[])],
    }]);
}

#[cfg(unix)]
#[test]
fn every_command_survives_newline_file_names_on_unix_only_as_windows_forbids_them() {
    survive(vec![Case {
        name: "newline names",
        build: newline_names,
        skipped: &[],
    }]);
}
