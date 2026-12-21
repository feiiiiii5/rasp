use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::thread::JoinHandle;

use regex::Regex;
use serde::Deserialize;

const EXAMPLES: &str = "tests/fixtures/docs";
const GUIDES: &str = "site/src/data/guides";
const PAGES: &str = "site/src/pages";
const DEBUG_BUILD_ONLY: &str = "warning: Detected debug build without --no-cache.";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Example {
    #[serde(default)]
    os: Vec<String>,
    #[serde(default)]
    env: BTreeMap<String, String>,
    serve: Option<Serve>,
    step: Vec<Step>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Serve {
    dir: String,
    #[serde(rename = "as")]
    shown_as: String,
}

struct Host {
    server: Arc<tiny_http::Server>,
    url: String,
    thread: Option<JoinHandle<()>>,
}

impl Host {
    fn start(dir: PathBuf) -> Self {
        let server = Arc::new(tiny_http::Server::http("127.0.0.1:0").unwrap());
        let url = format!(
            "http://127.0.0.1:{}",
            server.server_addr().to_ip().unwrap().port()
        );
        let thread = {
            let server = Arc::clone(&server);
            std::thread::spawn(move || {
                for request in server.incoming_requests() {
                    let file = dir.join(request.url().trim_start_matches('/'));
                    let response = std::fs::read(file).map_or_else(
                        |_| tiny_http::Response::from_data(Vec::new()).with_status_code(404),
                        tiny_http::Response::from_data,
                    );
                    drop(request.respond(response));
                }
            })
        };
        Self {
            server,
            url,
            thread: Some(thread),
        }
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        self.server.unblock();
        if let Some(thread) = self.thread.take() {
            thread.join().unwrap();
        }
    }
}

fn point_at(dir: &Path, from: &str, to: &str) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            point_at(&path, from, to);
        } else if let Ok(text) = std::fs::read_to_string(&path)
            && text.contains(from)
        {
            std::fs::write(&path, text.replace(from, to)).unwrap();
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Step {
    #[serde(default)]
    rasp: Vec<String>,
    #[serde(default)]
    git: Vec<String>,
    write: Option<String>,
    #[serde(default)]
    text: String,
    remove: Option<String>,
    #[serde(default = "here")]
    dir: String,
    #[serde(default)]
    exit: i32,
    #[serde(default)]
    show: Show,
    #[serde(default)]
    echo: bool,
    #[serde(default, rename = "show-cd")]
    show_cd: bool,
    #[serde(default)]
    keep: Vec<String>,
    head: Option<usize>,
    more: Option<String>,
}

#[derive(Deserialize, Default, Clone, Copy, PartialEq, Eq)]
enum Show {
    #[default]
    #[serde(rename = "stdout")]
    Stdout,
    #[serde(rename = "stderr")]
    Stderr,
    #[serde(rename = "merged")]
    Merged,
    #[serde(rename = "all")]
    All,
    #[serde(rename = "none")]
    Hidden,
}

fn here() -> String {
    ".".to_owned()
}

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn examples() -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(root().join(EXAMPLES))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn pages(dir: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            pages(&path, found);
        } else if path.extension().is_some_and(|ext| ext == "astro") {
            found.push(path);
        }
    }
}

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    let Ok(entries) = std::fs::read_dir(from) else {
        return;
    };
    for entry in entries {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            _ = std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn git(dir: &Path, temp: &Path, args: &[String]) {
    let out = Command::new("git")
        .args(["-c", "user.name=demo", "-c", "user.email=demo@example.com"])
        .args(args)
        .current_dir(dir)
        .env("GIT_CEILING_DIRECTORIES", temp)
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

const QUIET_TOOLS: &[(&str, &str)] = &[
    ("NPM_CONFIG_UPDATE_NOTIFIER", "false"),
    ("NPM_CONFIG_FUND", "false"),
    ("NPM_CONFIG_AUDIT", "false"),
    ("NO_UPDATE_NOTIFIER", "1"),
    ("COREPACK_ENABLE_DOWNLOAD_PROMPT", "0"),
    ("YARN_DISABLE_SELF_UPDATE_CHECK", "true"),
    ("YARN_ENABLE_TELEMETRY", "0"),
    ("PIP_DISABLE_PIP_VERSION_CHECK", "1"),
    ("PIP_NO_PYTHON_VERSION_WARNING", "1"),
];

fn command(
    step: &Step,
    env: &BTreeMap<String, String>,
    dir: &Path,
    home: &Path,
    temp: &Path,
) -> Command {
    let binary = PathBuf::from(env!("CARGO_BIN_EXE_rasp"));
    let mut path = vec![binary.parent().unwrap().to_path_buf()];
    path.extend(
        std::env::var_os("PATH")
            .map_or_default(|paths| std::env::split_paths(&paths).collect::<Vec<_>>()),
    );
    let mut command = Command::new(binary);
    _ = command
        .args(&step.rasp)
        .current_dir(dir)
        .env("NO_COLOR", "1")
        .env("HOME", home)
        .env("USERPROFILE", home)
        .env("XDG_CACHE_HOME", home.join(".cache"))
        .env("GIT_CEILING_DIRECTORIES", temp)
        .env("PATH", std::env::join_paths(path).unwrap())
        .env_remove("CI")
        .env_remove("GITHUB_ACTIONS")
        .env_remove("GITHUB_STEP_SUMMARY")
        .env_remove("RASP_HOME")
        .env_remove("RASP_OFFLINE")
        .env_remove("RASP_CACHE_DIR")
        .env_remove("RASP_NO_CACHE")
        .envs(QUIET_TOOLS.iter().copied())
        .envs(env)
        .stdin(Stdio::null());
    command
}

fn merged(mut command: Command) -> (Option<i32>, String) {
    let (mut reader, writer) = std::io::pipe().unwrap();
    _ = command.stdout(writer.try_clone().unwrap()).stderr(writer);
    let mut child = command.spawn().unwrap();
    drop(command);
    let mut text = String::new();
    _ = reader.read_to_string(&mut text).unwrap();
    (child.wait().unwrap().code(), text)
}

fn separate(mut command: Command, show: Show) -> (Option<i32>, String) {
    let out = command.output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    let text = match show {
        Show::Stderr => stderr.into_owned(),
        Show::All => format!("{stdout}{stderr}"),
        Show::Stdout | Show::Merged | Show::Hidden => stdout.into_owned(),
    };
    (out.status.code(), text)
}

fn display(text: &str, home: &Path) -> String {
    let mut text = text.replace("\r\n", "\n");
    let mut bases = Vec::new();
    if let Ok(real) = home.canonicalize() {
        bases.push(real.display().to_string());
    }
    bases.push(home.display().to_string());
    for base in bases {
        text = text.replace(&base, "/home/you");
    }
    let text = Regex::new(r#"/home/you\\[^\s`'"]*"#)
        .unwrap()
        .replace_all(&text, |found: &regex::Captures<'_>| {
            found[0].replace('\\', "/")
        });
    let mut shown = String::new();
    for line in text
        .lines()
        .filter(|line| line.trim_end() != DEBUG_BUILD_ONLY)
    {
        shown.push_str(line.trim_end());
        shown.push('\n');
    }
    format!("{}\n", shown.trim_matches('\n'))
}

fn shape(step: &Step, text: &str) -> String {
    let mut lines: Vec<&str> = text
        .lines()
        .filter(|line| {
            step.keep.is_empty() || step.keep.iter().any(|keep| line.starts_with(keep.as_str()))
        })
        .collect();
    if let Some(head) = step.head {
        lines.truncate(head);
    }
    let mut shown = String::new();
    if step.echo {
        if step.show_cd {
            _ = writeln!(shown, "$ cd {}", step.dir);
        }
        _ = writeln!(shown, "$ rasp {}", step.rasp.join(" "));
    }
    for line in lines {
        shown.push_str(line);
        shown.push('\n');
    }
    if let Some(more) = &step.more {
        shown.push_str(more);
        shown.push('\n');
    }
    shown
}

fn run(name: &str, example: &Example) -> String {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().join("home").join("you");
    copy_tree(&root().join(EXAMPLES).join(name).join("files"), &home);
    let host = example.serve.as_ref().map(|serve| {
        let host = Host::start(home.join(&serve.dir));
        point_at(&home, &serve.shown_as, &host.url);
        (host, serve.shown_as.as_str())
    });
    let mut shown = String::new();
    for step in &example.step {
        let dir = home.join(&step.dir);
        if let Some(target) = &step.remove {
            std::fs::remove_dir_all(home.join(target)).unwrap();
            continue;
        }
        if let Some(target) = &step.write {
            let path = dir.join(target);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, &step.text).unwrap();
            continue;
        }
        if !step.git.is_empty() {
            git(&dir, temp.path(), &step.git);
            continue;
        }
        let prepared = command(step, &example.env, &dir, &home, temp.path());
        let (code, text) = if step.show == Show::Merged {
            merged(prepared)
        } else {
            separate(prepared, step.show)
        };
        assert_eq!(
            code,
            Some(step.exit),
            "{name}: rasp {:?} exited with {code:?}\n{text}",
            step.rasp
        );
        if step.show != Show::Hidden {
            let mut text = display(&text, &home);
            if let Some((host, shown_as)) = &host {
                text = text.replace(&host.url, shown_as);
            }
            shown.push_str(&shape(step, &text));
        }
    }
    shown
}

fn normalise(text: &str) -> String {
    let time = Regex::new(r"\b\d+(?:\.\d+)?(?:ns|µs|us|ms|s)\b").unwrap();
    let hash = Regex::new(r"\b[0-9a-f]{16}\b").unwrap();
    let text = time.replace_all(text, "<time>");
    let text = hash.replace_all(&text, "<hash>");
    let mut lines = String::new();
    for line in text.lines() {
        lines.push_str(line.trim_end());
        lines.push('\n');
    }
    lines.trim_matches('\n').to_owned()
}

#[test]
fn package_managers_run_by_examples_print_no_update_notices() {
    let temp = tempfile::tempdir().unwrap();
    let step: Step = toml::from_str("rasp = [\"run\", \"lint\"]").unwrap();
    let command = command(
        &step,
        &BTreeMap::new(),
        temp.path(),
        temp.path(),
        temp.path(),
    );
    let set: BTreeMap<_, _> = command
        .get_envs()
        .filter_map(|(key, value)| Some((key.to_str()?, value?.to_str()?)))
        .collect();
    for (key, value) in QUIET_TOOLS {
        assert_eq!(set.get(key), Some(value), "{key}");
    }
}

#[test]
fn docs_console_examples_match_the_binary() {
    let update = std::env::var_os("RASP_UPDATE_DOCS").is_some();
    let mut failures = String::new();
    for name in examples() {
        let folder = root().join(EXAMPLES).join(&name);
        let example: Example =
            toml::from_str(&std::fs::read_to_string(folder.join("example.toml")).unwrap())
                .unwrap_or_else(|error| panic!("{name}/example.toml: {error}"));
        if !example.os.is_empty() && !example.os.iter().any(|os| os == std::env::consts::OS) {
            continue;
        }
        let actual = run(&name, &example);
        let expected_path = folder.join("output.txt");
        if update {
            std::fs::write(&expected_path, &actual).unwrap();
            continue;
        }
        let expected = std::fs::read_to_string(&expected_path).unwrap();
        if normalise(&expected) != normalise(&actual) {
            _ = writeln!(
                failures,
                "=== {name}: {EXAMPLES}/{name}/output.txt\n--- the docs show\n{expected}--- rasp prints\n{actual}"
            );
        }
    }
    assert!(
        failures.is_empty(),
        "docs examples differ from the binary; rerun with RASP_UPDATE_DOCS=1 after an intended change\n{failures}"
    );
}

#[test]
fn every_example_is_imported_by_a_guide_and_every_import_exists() {
    let import = Regex::new(r"tests/fixtures/docs/([a-z0-9-]+)/output\.txt\?raw").unwrap();
    let mut imported = BTreeSet::new();
    let mut sources = Vec::new();
    for entry in std::fs::read_dir(root().join(GUIDES)).unwrap() {
        sources.push(entry.unwrap().path());
    }
    pages(&root().join(PAGES), &mut sources);
    for source in sources {
        let text = std::fs::read_to_string(source).unwrap();
        for found in import.captures_iter(&text) {
            _ = imported.insert(found[1].to_owned());
        }
    }
    let folders: BTreeSet<String> = examples().into_iter().collect();
    assert_eq!(
        imported, folders,
        "every folder in {EXAMPLES} must be imported by a guide in {GUIDES} or a page in {PAGES}, and every import must name a folder"
    );
}
