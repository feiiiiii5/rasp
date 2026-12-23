use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

type Key = (String, u64, u64, String);

fn official() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("RASP_PARITY_LYCHEE") {
        return Some(PathBuf::from(path));
    }
    assert!(
        std::env::var_os("CI").is_none(),
        "RASP_PARITY_LYCHEE must point at the official lychee binary in CI"
    );
    None
}

const FILES: &[(&str, &str)] = &[
    (
        "README.md",
        "# Demo\n\n## Getting started\n\nRead the [guide](docs/guide.md) and [setup](docs/guide.md#setup).\nThese are broken: [missing](docs/nope.md), [anchor](#nowhere), [deep](docs/guide.md#install).\nThis works: [start](#getting-started) and [web](https://example.com).\n\n![logo](img/logo.png)\n",
    ),
    (
        "docs/guide.md",
        "# Guide\n\n## Setup\n\nBack to the [readme](../README.md#demo), or [a folder](../src/).\n",
    ),
    (
        "docs/notes with space.md",
        "# Notes\n\nSee [missing page](other%20page.md).\n",
    ),
];

fn project() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    _ = Command::new("git")
        .args(["init", "-q"])
        .current_dir(&root)
        .status()
        .unwrap();
    for (rel, text) in FILES {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    std::fs::create_dir_all(root.join("src")).unwrap();
    (dir, root)
}

fn lychee_findings(lychee: &Path, root: &Path) -> BTreeSet<Key> {
    let output = Command::new(lychee)
        .args([
            "--offline",
            "--include-fragments",
            "--no-progress",
            "--format",
            "json",
        ])
        .args(FILES.iter().map(|(rel, _)| *rel))
        .current_dir(root)
        .output()
        .unwrap();
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let mut keys = BTreeSet::new();
    for (input, entries) in report["error_map"].as_object().unwrap() {
        for entry in entries.as_array().unwrap() {
            let status = entry["status"]["text"].as_str().unwrap();
            let rule = if status.starts_with("File not found") {
                "links/missing-file"
            } else if status.starts_with("Cannot find fragment") {
                "links/missing-fragment"
            } else {
                "links/broken"
            };
            _ = keys.insert((
                input.replace('\\', "/"),
                entry["span"]["line"].as_u64().unwrap(),
                entry["span"]["column"].as_u64().unwrap(),
                rule.to_owned(),
            ));
        }
    }
    keys
}

fn rasp_findings(root: &Path) -> (BTreeSet<Key>, Vec<String>) {
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["lint", "--output-format", "json", "."])
        .current_dir(root)
        .env_remove("RASP_LYCHEE")
        .env_remove("GITHUB_ACTIONS")
        .output()
        .unwrap();
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap_or_else(|e| {
        panic!(
            "rasp lint printed invalid JSON ({e}): {}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    });
    let diagnostics = value["diagnostics"].as_array().unwrap();
    let keys = diagnostics
        .iter()
        .filter(|d| d["rule"].as_str().unwrap().starts_with("links/"))
        .map(|d| {
            (
                d["path"].as_str().unwrap().to_owned(),
                d["line"].as_u64().unwrap(),
                d["column"].as_u64().unwrap(),
                d["rule"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    let messages = diagnostics
        .iter()
        .map(|d| d["message"].as_str().unwrap().to_owned())
        .collect();
    (keys, messages)
}

#[test]
fn links_match_lychee() {
    let Some(lychee) = official() else {
        return;
    };
    let (_dir, root) = project();
    let want = lychee_findings(&lychee, &root);
    assert_eq!(want.len(), 5, "{want:?}");
    let (got, messages) = rasp_findings(&root);
    assert_eq!(got, want);
    assert!(
        messages.iter().any(|m| m.ends_with("docs/other page.md")),
        "{messages:?}"
    );
}

#[test]
fn links_from_the_site_root_are_only_checked_with_a_root_dir() {
    if official().is_none() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    std::fs::create_dir_all(root.join(".git")).unwrap();
    std::fs::write(
        root.join("README.md"),
        "[a](/docs/start)\n\n![b](/README.md)\n\n[c](missing.md)\n",
    )
    .unwrap();
    let found = |line: u64| {
        (
            "README.md".to_owned(),
            line,
            1,
            "links/missing-file".to_owned(),
        )
    };
    assert_eq!(rasp_findings(&root).0, BTreeSet::from([found(5)]));
    std::fs::write(root.join("lychee.toml"), "root_dir = \".\"\n").unwrap();
    assert_eq!(rasp_findings(&root).0, BTreeSet::from([found(1), found(5)]));
}

fn serve() -> String {
    use std::io::{BufRead as _, BufReader, Write as _};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    drop(std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut request = String::new();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            drop(reader.read_line(&mut request));
            loop {
                let mut header = String::new();
                if reader.read_line(&mut header).unwrap_or(0) <= 2 {
                    break;
                }
            }
            let status = if request.contains(" /ok ") {
                "200 OK"
            } else {
                "404 Not Found"
            };
            drop(write!(
                stream,
                "HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            ));
        }
    }));
    format!("http://{address}")
}

#[cfg(target_os = "linux")]
#[test]
fn the_installed_lychee_starts_on_any_linux() {
    let (_dir, root) = project();
    let tools = tempfile::tempdir().unwrap();
    let earlier = tools.path().join("lychee-0.24.2");
    std::fs::create_dir_all(&earlier).unwrap();
    std::fs::write(earlier.join("lychee"), "a build that needs /lib64/ld-linux").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["lint", "--output-format", "json", "."])
        .current_dir(&root)
        .env_remove("RASP_LYCHEE")
        .env("RASP_NO_CACHE", "1")
        .env("RASP_TOOLS_DIR", tools.path())
        .output()
        .unwrap();
    let installed = std::fs::read_dir(tools.path())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|dir| *dir != earlier)
        .map(|dir| dir.join("lychee"))
        .find(|path| path.is_file())
        .unwrap_or_else(|| panic!("{}", String::from_utf8_lossy(&output.stderr)));
    let loader = b"/ld-linux";
    assert!(
        !std::fs::read(installed)
            .unwrap()
            .windows(loader.len())
            .any(|window| window == loader),
        "lychee needs the system's glibc"
    );
}

#[test]
fn online_links_match_lychee() {
    let Some(lychee) = official() else {
        return;
    };
    let base = serve();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    _ = Command::new("git")
        .args(["init", "-q"])
        .current_dir(&root)
        .status()
        .unwrap();
    std::fs::write(
        root.join("README.md"),
        format!(
            "# Web\n\nUp: [ok]({base}/ok)\nDown: [gone]({base}/gone)\n\nAlso [missing](nope.md).\n"
        ),
    )
    .unwrap();
    let output = Command::new(&lychee)
        .args([
            "--cache",
            "--max-cache-age=1d",
            "--max-concurrency=16",
            "--host-concurrency=4",
            "--host-request-interval=100ms",
            "--max-retries=2",
            "--timeout=20",
            "--include-fragments",
            "--no-progress",
            "--format",
            "json",
            "README.md",
        ])
        .current_dir(&root)
        .output()
        .unwrap();
    std::fs::remove_file(root.join(".lycheecache")).unwrap();
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let mut want = BTreeSet::new();
    for entries in report["error_map"].as_object().unwrap().values() {
        for entry in entries.as_array().unwrap() {
            _ = want.insert(entry["span"]["line"].as_u64().unwrap());
        }
    }
    assert_eq!(want.len(), 2, "{want:?}");
    let run = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["lint", "--online", "--output-format", "json", "."])
        .current_dir(&root)
        .env_remove("RASP_LYCHEE")
        .env_remove("GITHUB_ACTIONS")
        .output()
        .unwrap();
    let value: serde_json::Value = serde_json::from_slice(&run.stdout).unwrap_or_else(|e| {
        panic!(
            "rasp lint printed invalid JSON ({e}): {}{}",
            String::from_utf8_lossy(&run.stdout),
            String::from_utf8_lossy(&run.stderr)
        )
    });
    let got: BTreeSet<u64> = value["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["line"].as_u64().unwrap())
        .collect();
    assert_eq!(got, want);
    assert!(
        root.join(".lycheecache").is_file(),
        "online runs are cached"
    );
    let offline = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["lint", "--output-format", "json", "."])
        .current_dir(&root)
        .env_remove("RASP_LYCHEE")
        .env_remove("GITHUB_ACTIONS")
        .output()
        .unwrap();
    let value: serde_json::Value = serde_json::from_slice(&offline.stdout).unwrap();
    assert_eq!(
        value["diagnostics"].as_array().unwrap().len(),
        1,
        "offline skips the web"
    );
}

#[test]
fn file_names_with_glob_characters_are_checked_like_lychee_walks_them() {
    let Some(lychee) = official() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    _ = Command::new("git")
        .args(["init", "-q"])
        .current_dir(&root)
        .status()
        .unwrap();
    std::fs::create_dir_all(root.join("docs")).unwrap();
    for (rel, text) in [
        (
            "docs/operator[].md",
            "# operator[]\n\nSee [the index](index.md) and [gone](gone.md).\n",
        ),
        ("docs/index.md", "# index\n\nSee [missing](nowhere.md).\n"),
        ("docs/{draft}.md", "# draft\n\nSee [lost](lost.md).\n"),
    ] {
        std::fs::write(root.join(rel), text).unwrap();
    }
    let output = Command::new(&lychee)
        .args([
            "--offline",
            "--include-fragments",
            "--no-progress",
            "--format",
            "json",
            "docs",
        ])
        .current_dir(&root)
        .output()
        .unwrap();
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let want: BTreeSet<String> = report["error_map"]
        .as_object()
        .unwrap()
        .keys()
        .map(|input| input.replace('\\', "/"))
        .collect();
    assert_eq!(want.len(), 3, "{report}");
    let (got, _) = rasp_findings(&root);
    let got: BTreeSet<String> = got.into_iter().map(|(path, ..)| path).collect();
    assert_eq!(got, want);
}

#[test]
fn links_to_headings_of_mdx_are_not_reported() {
    if official().is_none() {
        return;
    }
    let (_dir, root) = project();
    let write = |rel: &str, text: &str| std::fs::write(root.join(rel), text).unwrap();
    write(
        "docs/ids.md",
        "[a](#state) [b](page.mdx#set-up) [c](page.mdx#set-up-1) [d](page.mdx#rasp-fmt) [e](page.mdx#t%C3%A9) [f](page.mdx#gone) [g](#code) [h](#gone)\n\n## The state of it {/*state*/}\n\n```md\n## Code {/*code*/}\n```\n",
    );
    write(
        "docs/page.mdx",
        "<Steps>\n## Set up\n</Steps>\n\n<Steps>\n## Set up\n</Steps>\n\n<Box>\n### `rasp fmt`\n### T\u{e9}\n</Box>\n",
    );
    let (_, messages) = rasp_findings(&root);
    let mut missing: Vec<&str> = messages
        .iter()
        .filter_map(|message| message.strip_prefix("Cannot find fragment: "))
        .filter(|target| !target.starts_with("README.md") && !target.contains("guide.md"))
        .collect();
    missing.sort_unstable();
    assert_eq!(
        missing,
        ["docs/ids.md#code", "docs/ids.md#gone", "docs/page.mdx#gone"]
    );
}

#[test]
fn a_report_file_in_the_config_is_not_written() {
    if official().is_none() {
        return;
    }
    let (_dir, root) = project();
    std::fs::write(root.join("lychee.toml"), "output = \"report.txt\"\n").unwrap();
    std::fs::write(root.join("report.txt"), "mine\n").unwrap();
    let run = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["lint", "--output-format", "json", "."])
        .current_dir(&root)
        .env_remove("RASP_LYCHEE")
        .env_remove("GITHUB_ACTIONS")
        .output()
        .unwrap();
    let value: serde_json::Value = serde_json::from_slice(&run.stdout).unwrap();
    let broken = value["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["rule"].as_str().unwrap().starts_with("links/"))
        .count();
    assert_eq!(
        broken,
        5,
        "{}{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    assert_eq!(
        std::fs::read_to_string(root.join("report.txt")).unwrap(),
        "mine\n"
    );
}
