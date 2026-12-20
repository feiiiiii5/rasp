use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{Duration, SystemTime};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Compare {
    Lines,
    Tokens,
    Nul,
    Count,
    ExitOnly,
}

#[derive(Debug)]
struct Case {
    args: Vec<String>,
    compare: Compare,
    dir: &'static str,
}

fn case(args: &[&str]) -> Case {
    Case {
        args: args.iter().map(|a| (*a).to_owned()).collect(),
        compare: Compare::Lines,
        dir: "",
    }
}

fn with(compare: Compare, args: &[&str]) -> Case {
    Case {
        compare,
        ..case(args)
    }
}

fn inside(dir: &'static str, args: &[&str]) -> Case {
    Case { dir, ..case(args) }
}

fn fd_binary() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("FD_BIN") {
        return Some(PathBuf::from(path));
    }
    let mut candidates: Vec<PathBuf> =
        std::env::var_os("PATH").map_or_default(|paths| std::env::split_paths(&paths).collect());
    if let Some(home) = std::env::var_os("HOME") {
        candidates.push(Path::new(&home).join(".cargo/bin"));
    }
    let names: &[&str] = if cfg!(windows) { &["fd.exe"] } else { &["fd"] };
    candidates
        .iter()
        .flat_map(|dir| names.iter().map(move |name| dir.join(name)))
        .find(|path| {
            path.is_file()
                && Command::new(path)
                    .arg("--version")
                    .output()
                    .is_ok_and(|out| String::from_utf8_lossy(&out.stdout).starts_with("fd "))
        })
}

fn write(root: &Path, rel: &str, bytes: usize) {
    let path = root.join(rel);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(&path, "x".repeat(bytes)).unwrap();
}

fn age(root: &Path, rel: &str, seconds: u64) {
    let when = SystemTime::now() - Duration::from_secs(seconds);
    std::fs::File::options()
        .write(true)
        .open(root.join(rel))
        .unwrap()
        .set_modified(when)
        .unwrap();
}

fn fixture() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir_all(root.join(".git")).unwrap();
    std::fs::create_dir_all(root.join("config")).unwrap();
    std::fs::create_dir_all(root.join("emptydir")).unwrap();
    for (rel, bytes) in [
        ("a.txt", 10),
        ("b.TXT", 20),
        ("README.md", 300),
        ("src/main.rs", 1200),
        ("src/lib.rs", 3000),
        ("src/generated.rs", 50),
        ("src/nested/deep/file.rs", 70),
        ("src/nested/deep/data.json", 2_100_000),
        ("docs/guide.md", 900),
        ("docs/notes.txt.bak", 15),
        (".hidden_file", 5),
        (".config/settings.toml", 40),
        ("ignored.log", 8),
        ("build/out.bin", 4096),
        ("secret/key.pem", 64),
        ("fdignored.txt", 3),
        ("custom_ignored.dat", 3),
        ("ünïcödé.txt", 12),
        ("日本語/ファイル.md", 30),
        ("with space.txt", 7),
        ("Makefile", 100),
        ("archive.tar.gz", 1500),
        ("old.txt", 10),
        ("sub/inner/target.rs", 11),
        ("sub/inner/skip.tmp", 11),
    ] {
        write(root, rel, bytes);
    }
    std::fs::write(root.join("empty.txt"), "").unwrap();
    std::fs::write(root.join(".gitignore"), "*.log\nbuild/\nsub/inner/*.tmp\n").unwrap();
    std::fs::write(root.join("src/.gitignore"), "generated.rs\n").unwrap();
    std::fs::write(root.join(".ignore"), "secret/\n").unwrap();
    std::fs::write(root.join(".fdignore"), "fdignored.txt\n").unwrap();
    std::fs::write(root.join("config/extra-ignore"), "custom_ignored.dat\n").unwrap();
    age(root, "old.txt", 4 * 365 * 24 * 3600);
    age(root, "docs/guide.md", 10 * 24 * 3600);
    age(root, "README.md", 3 * 3600);
    unix_extras(root);
    dir
}

#[cfg(unix)]
fn unix_extras(root: &Path) {
    use std::os::unix::fs::{PermissionsExt, symlink};
    write(root, "script.sh", 20);
    write(root, "bin/tool", 20);
    for rel in ["script.sh", "bin/tool"] {
        std::fs::set_permissions(root.join(rel), std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    symlink("a.txt", root.join("link_to_a")).unwrap();
    symlink("src", root.join("link_dir")).unwrap();
    symlink("missing", root.join("broken_link")).unwrap();
    let status = Command::new("mkfifo")
        .arg(root.join("pipe"))
        .status()
        .unwrap();
    assert!(status.success(), "mkfifo failed");
    let socket = std::os::unix::net::UnixListener::bind(root.join("sock")).unwrap();
    drop(socket);
}

#[cfg(not(unix))]
fn unix_extras(_root: &Path) {}

fn run(binary: &Path, prefix: &[&str], cwd: &Path, args: &[String], config: &Path) -> Output {
    Command::new(binary)
        .args(prefix)
        .args(args)
        .current_dir(cwd)
        .env("XDG_CONFIG_HOME", config)
        .env("HOME", config)
        .env("NO_COLOR", "1")
        .env("LS_COLORS", "di=34:ln=36:ex=32:*.rs=33:*.md=35")
        .env_remove("FD_BIN")
        .output()
        .unwrap()
}

fn normalize(output: &Output, compare: Compare) -> (Option<i32>, Vec<String>) {
    let text = String::from_utf8_lossy(&output.stdout);
    let mut items: Vec<String> = match compare {
        Compare::Lines => text.lines().map(str::to_owned).collect(),
        Compare::Tokens => text.split_whitespace().map(str::to_owned).collect(),
        Compare::Nul => text.split('\0').map(str::to_owned).collect(),
        Compare::Count => vec![text.lines().count().to_string()],
        Compare::ExitOnly => Vec::new(),
    };
    items.sort_unstable();
    (output.status.code(), items)
}

fn cases(user: &str) -> Vec<Case> {
    let owner = user.to_owned();
    let not_root = format!("!{}", if user == "root" { "nobody" } else { "root" });
    let owner_name: &'static str = Box::leak(owner.into_boxed_str());
    let not_root: &'static str = Box::leak(not_root.into_boxed_str());
    let group: &'static str = Box::leak(format!("{user}:").into_boxed_str());
    let mut all = vec![
        case(&[]),
        case(&["."]),
        case(&["main"]),
        case(&["txt"]),
        case(&["TXT"]),
        case(&["-s", "txt"]),
        case(&["-i", "TXT"]),
        case(&["--case-sensitive", "readme"]),
        case(&["--ignore-case", "readme"]),
        case(&["^[a-c]"]),
        case(&["\\.rs$"]),
        case(&["ü"]),
        case(&["ファイル"]),
        case(&["with space"]),
        case(&["-g", "*.rs"]),
        case(&["--glob", "*.{md,txt}"]),
        case(&["-g", "-p", "**/nested/**"]),
        case(&["-g", "-p", "**/src/*.rs"]),
        case(&["--glob", "--full-path", "*src*"]),
        case(&["-F", "a.t"]),
        case(&["--fixed-strings", "."]),
        case(&["-p", "src.*deep"]),
        case(&["--full-path", "nested/deep/file"]),
        case(&["--and", "deep", "file"]),
        case(&["file", "--and", "\\.rs"]),
        case(&["-e", "rs"]),
        case(&["-e", "md", "-e", "txt"]),
        case(&["--extension", ".gz"]),
        case(&["-e", "TXT"]),
        case(&["-e", "rs", "main"]),
        case(&["-t", "f"]),
        case(&["-t", "d"]),
        case(&["-t", "l"]),
        case(&["-t", "x"]),
        case(&["-t", "e"]),
        case(&["-t", "e", "-t", "f"]),
        case(&["-t", "e", "-t", "d"]),
        case(&["-t", "s"]),
        case(&["-t", "p"]),
        case(&["--type", "file", "--type", "symlink"]),
        case(&["--type", "directory", "-H"]),
        case(&["--type", "executable", "-H"]),
        case(&["-H"]),
        case(&["--hidden", "settings"]),
        case(&["-I"]),
        case(&["--no-ignore", "-H"]),
        case(&["-u"]),
        case(&["-uu"]),
        case(&["--unrestricted"]),
        case(&["--no-ignore-vcs"]),
        case(&["--no-require-git", "--no-ignore-vcs"]),
        case(&["--ignore-file", "config/extra-ignore"]),
        case(&["--no-hidden", "-H"]),
        case(&["-H", "--no-hidden"]),
        case(&["-I", "--ignore"]),
        case(&["-d", "1"]),
        case(&["--max-depth", "2"]),
        case(&["--min-depth", "3"]),
        case(&["--min-depth", "2", "--max-depth", "3"]),
        case(&["--exact-depth", "2"]),
        case(&["-E", "*.rs"]),
        case(&["--exclude", "src", "--exclude", "*.md"]),
        case(&["-E", "nested/deep"]),
        case(&["-L"]),
        case(&["--follow", "-t", "l"]),
        case(&["-L", "-t", "d"]),
        case(&["-a"]),
        case(&["--absolute-path", "rs$"]),
        case(&["-a", "-L", "main"]),
        case(&["-S", "+1k"]),
        case(&["-S", "-1k"]),
        case(&["--size", "+2m"]),
        case(&["-S", "+1ki", "-S", "-3ki"]),
        case(&["-S", "1500b"]),
        case(&["-S", "-20b"]),
        case(&["-S", "+1mi"]),
        case(&["-S", "-1g"]),
        case(&["-S", "+1gi"]),
        case(&["--changed-within", "1d"]),
        case(&["--changed-within", "2weeks"]),
        case(&["--changed-before", "1d"]),
        case(&["--changed-before", "2021-01-01"]),
        case(&["--changed-within", "2021-01-01 00:00:00"]),
        case(&["--change-older-than", "1y"]),
        case(&["--change-newer-than", "5h"]),
        case(&["--newer", "1h"]),
        case(&["--older", "30d"]),
        case(&["--changed-within", "@1600000000"]),
        with(Compare::Nul, &["-0"]),
        case(&["--max-results", "100"]),
        with(Compare::Count, &["--max-results", "3"]),
        with(Compare::Count, &["-1"]),
        with(Compare::Count, &["-1", "rs$"]),
        with(Compare::ExitOnly, &["-q", "main"]),
        with(Compare::ExitOnly, &["--quiet", "nothing-matches-this"]),
        case(&["nothing-matches-this"]),
        case(&["--base-directory", "src"]),
        case(&["--base-directory", "src", "rs"]),
        case(&["--base-directory", "src", "-a"]),
        case(&["--strip-cwd-prefix"]),
        case(&["--strip-cwd-prefix=never"]),
        case(&["--strip-cwd-prefix=always", "-x", "echo"]),
        case(&["--strip-cwd-prefix=auto"]),
        case(&["--path-separator", "+"]),
        case(&["--path-separator=//"]),
        case(&[".", "src", "docs"]),
        case(&["rs", "./src"]),
        case(&["rs", "src/"]),
        case(&["--search-path", "src", "--search-path", "docs"]),
        case(&["--search-path", "src", "rs"]),
        case(&["--prune", "nested"]),
        case(&["--prune", "-t", "d"]),
        case(&["-j", "1"]),
        case(&["--threads", "4", "rs"]),
        case(&["--format", "{}"]),
        case(&["--format", "{/}"]),
        case(&["--format", "{//}"]),
        case(&["--format", "{.}"]),
        case(&["--format", "{/.}"]),
        case(&["--format", "[{{}}] {/} in {//}"]),
        case(&["--hyperlink=always"]),
        case(&["--hyperlink", "-t", "f"]),
        case(&["--hyperlink=never"]),
        case(&["--color", "always"]),
        case(&["-c", "always", "-H", "-t", "l"]),
        case(&["--color=never"]),
        case(&["--color=auto"]),
        case(&["--color=always", "--hyperlink=always", "rs"]),
        case(&["-x", "echo"]),
        case(&["-x", "echo", "{}"]),
        case(&["-x", "echo", "{/}"]),
        case(&["-x", "echo", "{//}"]),
        case(&["-x", "echo", "{.}"]),
        case(&["-x", "echo", "{/.}"]),
        case(&["-x", "echo", "[{}]", "{/}", "{{literal}}"]),
        case(&["-e", "rs", "-x", "echo", "a", ";", "-x", "echo", "b"]),
        case(&["--exec", "echo", "found", "{/}", ";", "rs"]),
        with(Compare::Tokens, &["-X", "echo"]),
        with(Compare::Tokens, &["-X", "echo", "{/}"]),
        with(Compare::Tokens, &["-X", "echo", "{//}"]),
        with(Compare::Tokens, &["-X", "echo", "{.}"]),
        with(Compare::Tokens, &["--exec-batch", "echo", "{/.}"]),
        with(Compare::Tokens, &["-X", "echo", "--batch-size", "2"]),
        with(
            Compare::Count,
            &["--batch-size", "3", "-t", "f", "-X", "echo"],
        ),
        with(Compare::ExitOnly, &["-x", "false"]),
        with(Compare::ExitOnly, &["-X", "false"]),
        with(Compare::ExitOnly, &["-x", "true"]),
        case(&["-l", "-t", "f", "rs$"]),
        case(&["--list-details", "-t", "d"]),
        case(&["-o", owner_name]),
        case(&["--owner", group]),
        case(&["-o", not_root]),
        case(&["--show-errors"]),
        case(&["--one-file-system"]),
        case(&["--ignore-contain", "deep"]),
        case(&["--exact", "main.rs"]),
        case(&["--exact", "main"]),
        inside("src", &[]),
        inside("src", &["--no-ignore-parent"]),
        inside("sub", &[]),
        inside("sub", &["--no-ignore-parent"]),
        inside("sub/inner", &["-H"]),
        inside("sub", &["..", "-d", "1"]),
        with(Compare::Nul, &["-0", "-t", "f"]),
        with(Compare::Nul, &["--print0", "-x", "echo"]),
        case(&["[invalid"]),
        case(&["src/main"]),
        case(&["^\\."]),
        case(&["x", "does-not-exist"]),
        case(&["x", "a.txt"]),
        case(&["--base-directory", "does-not-exist"]),
        case(&["-S", "12q"]),
        case(&["--changed-within", "yesterday-ish"]),
        case(&["-t", "nonsense"]),
        case(&["-j", "0"]),
        case(&["-X", "echo", "{}", "{/}"]),
        case(&["--max-depth", "abc"]),
        case(&["-o", "no-such-user-xyz"]),
        case(&["-x", "echo", "-q"]),
    ];
    if cfg!(unix) && Path::new("/dev/null").exists() {
        all.push(case(&["-t", "c", "^null$", "/dev", "-d", "1"]));
        all.push(case(&[
            "-t",
            "b",
            "--max-results",
            "1000",
            ".",
            "/dev",
            "-d",
            "1",
        ]));
    }
    all
}

#[test]
fn files_matches_fd_for_every_flag() {
    let Some(fd) = fd_binary() else {
        assert!(
            std::env::var_os("CI").is_none(),
            "fd must be installed in CI for the parity suite"
        );
        return;
    };
    let rasp = PathBuf::from(env!("CARGO_BIN_EXE_rasp"));
    let dir = fixture();
    let config = tempfile::tempdir().unwrap();
    let user = std::env::var("USER")
        .or_else(|_| std::env::var("USERNAME"))
        .unwrap_or_else(|_| "root".to_owned());
    let mut failures = Vec::new();
    let total = cases(&user).len();
    for case in cases(&user) {
        if !cfg!(unix)
            && case.args.iter().any(|a| {
                [
                    "-o",
                    "--owner",
                    "-l",
                    "--list-details",
                    "s",
                    "p",
                    "x",
                    "--hyperlink=always",
                ]
                .contains(&a.as_str())
            })
        {
            continue;
        }
        let cwd = dir.path().join(case.dir);
        let separator: &[&str] = if cfg!(windows)
            && !case
                .args
                .iter()
                .any(|arg| arg.starts_with("--path-separator"))
        {
            &["--path-separator", "/"]
        } else {
            &[]
        };
        let expected = normalize(
            &run(&fd, separator, &cwd, &case.args, config.path()),
            case.compare,
        );
        let actual = normalize(
            &run(&rasp, &["files"], &cwd, &case.args, config.path()),
            case.compare,
        );
        if expected != actual {
            failures.push(format!(
                "args {:?} in {:?}\n  fd:   {:?}\n  rasp: {:?}",
                case.args, case.dir, expected, actual
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {total} cases differ from fd:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn files_respects_raspignore() {
    let dir = fixture();
    std::fs::write(dir.path().join(".raspignore"), "*.md\n").unwrap();
    let config = tempfile::tempdir().unwrap();
    let rasp = PathBuf::from(env!("CARGO_BIN_EXE_rasp"));
    let shown = run(&rasp, &["files"], dir.path(), &[], config.path());
    let text = String::from_utf8_lossy(&shown.stdout);
    assert!(!text.contains("README.md"), "raspignore hides markdown");
    assert!(text.contains("a.txt"), "other files still listed");
    let all = run(
        &rasp,
        &["files"],
        dir.path(),
        &["-I".to_owned(), "md$".to_owned()],
        config.path(),
    );
    assert!(
        String::from_utf8_lossy(&all.stdout).contains("README.md"),
        "--no-ignore lifts raspignore"
    );
}
