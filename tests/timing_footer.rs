#![cfg(unix)]

use std::io::Read;
use std::path::Path;
use std::process::Command;
use std::sync::LazyLock;
use std::sync::mpsc;
use std::time::Duration;

use portable_pty::{CommandBuilder, PtySize, native_pty_system};
use regex::Regex;

static TIMING: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r" in \d+(?:\.\d+)?(?:µs|ms|s)$").unwrap());
static ANSI: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\x1b\[[0-9;?]*[A-Za-z]|\x1b\][^\x07]*\x07").unwrap());

const EXCLUDED: &[&str] = &["help", "mcp", "hook", "update"];

const ARGUMENTS: &[(&str, &[&str])] = &[
    ("explain", &["trailing-whitespace"]),
    ("schema validate", &["package.json"]),
    ("hooks run", &["pre-commit"]),
    ("i18n split", &["messages/en.json", "--dry-run"]),
    ("i18n merge", &["messages", "--dry-run"]),
    ("i18n translate", &["--print-prompt"]),
    ("new package", &["demo"]),
    ("audit web", &["--static-only", "dist"]),
    ("audit merge", &["shards"]),
    ("grep", &["cart"]),
    ("files", &["cart"]),
    ("run", &["hello"]),
    ("doctor packs show", &["rasp/strict"]),
];

const SHARD: &str = r#"{"passed":true,"lighthouse":null,"chrome":null,"runs":1,"results":[],"findings":[],"static":[],"baseline":null,"shard":{"index":1,"total":1},"plan":"a"}"#;

const FIXTURE: &[(&str, &str)] = &[
    (
        "package.json",
        "{\n  \"name\": \"shop\",\n  \"private\": true,\n  \"workspaces\": [\"packages/*\"]\n}\n",
    ),
    (
        "packages/web/package.json",
        "{\n  \"name\": \"web\",\n  \"version\": \"1.0.0\"\n}\n",
    ),
    (
        "src/cart.ts",
        "export const cart = (items: number[]) => items.length;\n",
    ),
    ("src/cart.py", "def total(items):\n    return sum(items)\n"),
    (
        "messages/en.json",
        "{\n  \"Home\": {\n    \"title\": \"Hi\"\n  }\n}\n",
    ),
    (
        "messages/fr.json",
        "{\n  \"Home\": {\n    \"title\": \"Salut\"\n  }\n}\n",
    ),
    (".env", "PORT=8080\n"),
    (
        "rasp.toml",
        "[env]\nfiles = [\".env\"]\n\n[env.vars.PORT]\ntype = \"int\"\n\n[tasks.hello]\nrun = \"echo hello\"\n\n[[hooks.pre-commit.commands]]\nname = \"check\"\nrun = \"rasp check --staged\"\n",
    ),
    (
        "dist/index.html",
        "<!doctype html>\n<html lang=\"en\">\n<head><title>Shop</title></head>\n<body><h1>Shop</h1></body>\n</html>\n",
    ),
];

fn fixture() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (path, text) in FIXTURE {
        let path = dir.path().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    for args in [
        &["init", "-q", "-b", "main"][..],
        &["add", "-A"],
        &[
            "-c",
            "user.name=demo",
            "-c",
            "user.email=demo@example.com",
            "commit",
            "-q",
            "--no-verify",
            "-m",
            "start",
        ],
    ] {
        let status = Command::new("git")
            .args(args)
            .current_dir(dir.path())
            .env_remove("GIT_DIR")
            .env_remove("GIT_INDEX_FILE")
            .status()
            .unwrap();
        assert!(status.success(), "git {args:?}");
    }
    dir
}

fn plain(text: &str) -> String {
    ANSI.replace_all(text, "").replace('\r', "")
}

fn in_terminal(dir: &Path, args: &[&str]) -> String {
    let pty = native_pty_system()
        .openpty(PtySize {
            rows: 60,
            cols: 200,
            pixel_width: 0,
            pixel_height: 0,
        })
        .unwrap();
    let mut command = CommandBuilder::new(env!("CARGO_BIN_EXE_rasp"));
    command.args(args);
    command.cwd(dir);
    command.env("NO_COLOR", "1");
    command.env("RASP_NO_CACHE", "1");
    command.env("RASP_CACHE_DIR", dir.join(".rasp-test-cache"));
    command.env("GIT_CEILING_DIRECTORIES", dir.parent().unwrap());
    for name in [
        "GITHUB_ACTIONS",
        "GITHUB_STEP_SUMMARY",
        "CI",
        "GIT_DIR",
        "GIT_INDEX_FILE",
    ] {
        command.env_remove(name);
    }
    let mut child = pty.slave.spawn_command(command).unwrap();
    drop(pty.slave);
    let mut reader = pty.master.try_clone_reader().unwrap();
    let (send, receive) = mpsc::channel();
    drop(std::thread::spawn(move || {
        let mut buffer = [0_u8; 4096];
        while let Ok(read) = reader.read(&mut buffer) {
            if read == 0 || send.send(buffer[..read].to_vec()).is_err() {
                break;
            }
        }
    }));
    drop(child.wait().unwrap());
    let mut output = Vec::new();
    while let Ok(chunk) = receive.recv_timeout(Duration::from_millis(500)) {
        output.extend(chunk);
    }
    plain(&String::from_utf8_lossy(&output))
}

fn last_line(output: &str) -> &str {
    output
        .lines()
        .rev()
        .map(str::trim_end)
        .find(|line| !line.is_empty() && *line != "^D")
        .unwrap_or_default()
}

fn subcommands(path: &[&str]) -> (Vec<String>, bool) {
    let mut args = path.to_vec();
    args.push("--help");
    let help = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(&args)
        .env("NO_COLOR", "1")
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&help.stdout).into_owned();
    let Some(usage) = text.lines().find(|line| line.starts_with("Usage: rasp")) else {
        return (Vec::new(), false);
    };
    let runnable = !usage.contains("<COMMAND>");
    let children = text
        .lines()
        .skip_while(|line| !line.starts_with("Commands:"))
        .skip(1)
        .take_while(|line| line.starts_with("  "))
        .filter(|line| !line.starts_with("   "))
        .filter_map(|line| line.split_whitespace().next())
        .filter(|name| !EXCLUDED.contains(name))
        .map(str::to_owned)
        .collect();
    (children, runnable)
}

fn leaves(path: &[String], found: &mut Vec<Vec<String>>) {
    let borrowed: Vec<&str> = path.iter().map(String::as_str).collect();
    let (children, runnable) = if path.len() < 3 {
        subcommands(&borrowed)
    } else {
        (Vec::new(), true)
    };
    if children.is_empty() || (runnable && !path.is_empty()) {
        found.push(path.to_vec());
    }
    if children.is_empty() {
        return;
    }
    for child in children {
        let mut next = path.to_vec();
        next.push(child);
        leaves(&next, found);
    }
}

#[test]
fn every_subcommand_ends_with_how_long_it_took() {
    let mut commands = Vec::new();
    leaves(&[], &mut commands);
    commands.push(Vec::new());
    assert!(commands.len() > 25, "{commands:?}");
    let mut missing = Vec::new();
    for command in &commands {
        let name = command.join(" ");
        let mut args: Vec<&str> = command.iter().map(String::as_str).collect();
        if let Some((_, extra)) = ARGUMENTS.iter().find(|(path, _)| *path == name) {
            args.extend_from_slice(extra);
        }
        let dir = fixture();
        if name == "audit merge" {
            std::fs::create_dir_all(dir.path().join("shards")).unwrap();
            std::fs::write(dir.path().join("shards/report.json"), SHARD).unwrap();
        }
        let output = in_terminal(dir.path(), &args);
        let last = last_line(&output);
        if !TIMING.is_match(last) {
            missing.push(format!("rasp {}: {last:?}\n{output}", args.join(" ")));
        }
    }
    assert!(missing.is_empty(), "{}", missing.join("\n\n"));
}

#[test]
fn quiet_and_machine_formats_print_no_timing_line() {
    let dir = fixture();
    for args in [
        &["check", "--quiet"][..],
        &["check", "--format", "json"],
        &["check", "--format", "sarif"],
        &["spell", "-q"],
        &["env", "check", "-q"],
        &["i18n", "check", "--quiet"],
        &["schema", "validate", "package.json", "--format", "json"],
        &["lint", "--output-format", "json"],
        &["lint", "-q"],
        &["grep", "-q", "cart"],
        &["grep", "--json", "cart"],
        &["files", "-q", "cart"],
        &["loc", "-o", "json"],
        &["deadcode", "--reporter", "json"],
        &["rules", "--json"],
        &["workspaces", "--json"],
        &["plan", "--json"],
        &["hooks", "list", "--json"],
        &["cache", "stats", "--json"],
    ] {
        let output = in_terminal(dir.path(), args);
        assert!(
            !output.lines().any(|line| TIMING.is_match(line.trim_end())),
            "rasp {}\n{output}",
            args.join(" ")
        );
    }
}

#[test]
fn piped_files_grep_and_loc_print_what_main_printed() {
    let dir = fixture();
    for (args, expected) in [
        (
            &["files", "cart", "-j", "1"][..],
            "src/cart.py\nsrc/cart.ts\n",
        ),
        (
            &["grep", "--sort", "path", "items"],
            "src/cart.py:def total(items):\nsrc/cart.py:    return sum(items)\nsrc/cart.ts:export const cart = (items: number[]) => items.length;\n",
        ),
        (
            &["loc"],
            "━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━\n Language              Files        Lines         Code     Comments       Blanks\n━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━\n HTML                      1            5            5            0            0\n JSON                      4           19           19            0            0\n Python                    1            2            2            0            0\n TOML                      1           12            9            0            3\n TypeScript                1            1            1            0            0\n━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━\n Total                     8           39           36            0            3\n━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━\n",
        ),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
            .args(args)
            .current_dir(dir.path())
            .env("NO_COLOR", "1")
            .env_remove("GITHUB_ACTIONS")
            .output()
            .unwrap();
        let mut printed: Vec<&str> = std::str::from_utf8(&output.stdout)
            .unwrap()
            .lines()
            .collect();
        let mut wanted: Vec<&str> = expected.lines().collect();
        if args[0] == "files" {
            printed.sort_unstable();
            wanted.sort_unstable();
        }
        assert_eq!(printed, wanted, "rasp {}", args.join(" "));
        assert!(
            output.stderr.is_empty(),
            "rasp {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}
