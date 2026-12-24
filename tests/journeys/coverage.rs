use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use ring::signature::{Ed25519KeyPair, KeyPair as _};
use serde_json::{Value, json};

use super::{Journey, RASP};

#[derive(Debug, Clone)]
struct ApiCall {
    method: String,
    path: String,
    authorization: String,
    body: Value,
}

struct GitHubApi {
    http: Arc<tiny_http::Server>,
    calls: Arc<Mutex<Vec<ApiCall>>>,
    refuse: Arc<Mutex<bool>>,
    thread: Option<JoinHandle<()>>,
}

impl GitHubApi {
    fn start() -> Self {
        let http = Arc::new(tiny_http::Server::http("127.0.0.1:0").unwrap());
        let calls: Arc<Mutex<Vec<ApiCall>>> = Arc::default();
        let refuse: Arc<Mutex<bool>> = Arc::default();
        let thread = {
            let (server, calls, refuse) =
                (Arc::clone(&http), Arc::clone(&calls), Arc::clone(&refuse));
            std::thread::spawn(move || {
                for mut request in server.incoming_requests() {
                    let mut text = String::new();
                    drop(request.as_reader().read_to_string(&mut text));
                    let authorization = request
                        .headers()
                        .iter()
                        .find(|header| header.field.equiv("Authorization"))
                        .map_or_else(String::new, |header| header.value.to_string());
                    calls.lock().unwrap().push(ApiCall {
                        method: request.method().to_string(),
                        path: request.url().to_owned(),
                        authorization,
                        body: serde_json::from_str(&text).unwrap_or(Value::Null),
                    });
                    let response = if *refuse.lock().unwrap() {
                        tiny_http::Response::from_string(
                            "{\"message\":\"Resource not accessible by integration\"}",
                        )
                        .with_status_code(403)
                    } else {
                        tiny_http::Response::from_string(
                            json!({"id": 7, "html_url": "https://github.com/acme/shop/runs/7"})
                                .to_string(),
                        )
                    };
                    drop(request.respond(response));
                }
            })
        };
        Self {
            http,
            calls,
            refuse,
            thread: Some(thread),
        }
    }

    fn url(&self) -> String {
        format!(
            "http://127.0.0.1:{}",
            self.http.server_addr().to_ip().unwrap().port()
        )
    }

    fn take(&self) -> Vec<ApiCall> {
        std::mem::take(&mut *self.calls.lock().unwrap())
    }

    fn refuse(&self) {
        *self.refuse.lock().unwrap() = true;
    }
}

impl Drop for GitHubApi {
    fn drop(&mut self) {
        self.http.unblock();
        if let Some(thread) = self.thread.take() {
            thread.join().unwrap();
        }
    }
}

fn dashed(lines: usize) -> String {
    (1..=lines).fold(String::new(), |mut text, line| {
        _ = writeln!(text, "Step {line} \u{2014} done.");
        text
    })
}

fn annotations(call: &ApiCall) -> Vec<&Value> {
    call.body["output"]["annotations"]
        .as_array()
        .map_or_else(Vec::new, |list| list.iter().collect())
}

#[test]
fn a_pull_request_gets_one_check_run_with_every_finding_annotated() {
    let repo = Journey::new(&[
        ("rasp.toml", "[rules]\nno-em-dash = \"error\"\n"),
        ("docs/guide.md", &dashed(60)),
        ("notes.md", "# Notes\n\nShip it \u{2014} today.\n"),
    ]);
    let api = GitHubApi::start();
    let workspace = repo.root.parent().unwrap();
    let event = workspace.join("event.json");
    std::fs::write(
        &event,
        json!({"pull_request": {"head": {"sha": "head0000"}}}).to_string(),
    )
    .unwrap();
    let url = api.url();
    let event = event.to_string_lossy().into_owned();
    let workspace = workspace.to_string_lossy().into_owned();
    let actions = [
        ("GITHUB_ACTIONS", "true"),
        ("GITHUB_REPOSITORY", "acme/shop"),
        ("GITHUB_SHA", "merge0000"),
        ("GITHUB_EVENT_PATH", event.as_str()),
        ("GITHUB_API_URL", url.as_str()),
        ("GITHUB_WORKSPACE", workspace.as_str()),
    ];

    let without_token = repo.rasp_with(&["check"], &actions, 1);
    assert!(api.take().is_empty(), "{without_token}");
    assert!(
        without_token.contains("::notice title=rasp::GitHub shows only 10 errors and 10 warnings per step as annotations; set GITHUB_TOKEN with checks: write to annotate all 61 findings in a check run"),
        "{without_token}"
    );
    assert!(
        without_token.contains(
            "::error file=notes.md,line=3,col=9,endLine=3,endColumn=10,title=rasp no-em-dash::"
        ),
        "{without_token}"
    );

    let mut with_token = actions.to_vec();
    with_token.extend([
        ("GITHUB_TOKEN", "workflow-token"),
        ("RASP_GITHUB_TOKEN", "app-token"),
        ("RASP_CHECK_NAME", "rasp / docs"),
    ]);
    let published = repo.rasp_with(&["check"], &with_token, 1);
    assert!(
        published.contains(
            "rasp: 61 annotations in the check run rasp / docs: https://github.com/acme/shop/runs/7"
        ),
        "{published}"
    );
    assert!(!published.contains("::error file="), "{published}");
    let calls = api.take();
    assert_eq!(
        calls
            .iter()
            .map(|call| format!("{} {}", call.method, call.path))
            .collect::<Vec<_>>(),
        [
            "POST /repos/acme/shop/check-runs",
            "PATCH /repos/acme/shop/check-runs/7"
        ],
        "{published}"
    );
    assert!(
        calls
            .iter()
            .all(|call| call.authorization == "Bearer app-token")
    );
    let created = &calls[0].body;
    assert_eq!(created["name"], "rasp / docs");
    assert_eq!(created["head_sha"], "head0000");
    assert_eq!(created["conclusion"], "failure");
    assert_eq!(created["output"]["title"], "61 errors, 0 warnings");
    assert_eq!(annotations(&calls[0]).len(), 50);
    assert_eq!(annotations(&calls[1]).len(), 11);
    let notes = annotations(&calls[1])
        .into_iter()
        .chain(annotations(&calls[0]))
        .find(|annotation| annotation["path"] == "repo/notes.md")
        .unwrap_or_else(|| panic!("{calls:#?}"));
    assert_eq!(notes["start_line"], 3);
    assert_eq!(notes["start_column"], 9);
    assert_eq!(notes["annotation_level"], "failure");
    assert_eq!(notes["title"], "rasp no-em-dash");

    api.refuse();
    let refused = repo.rasp_with(&["check"], &with_token, 1);
    assert!(
        refused.contains("::notice title=rasp::could not create the check run rasp / docs (HTTP 403), so the findings are annotated with workflow commands"),
        "{refused}"
    );
    assert!(
        refused.contains("::error file=notes.md,line=3,"),
        "{refused}"
    );
}

const RELEASE_TASKS: &str = r#"[tasks.stamp]
run = "printf '%s|%s|%s|%s\n' \"$RASP_TASK\" \"$RASP_TASK_ID\" \"$CHANNEL\" \"$(basename \"$PWD\")\" > stamp.txt"
cwd = "tools"
env = { CHANNEL = "beta" }
inputs = ["tools/VERSION"]
outputs = ["tools/stamp.txt"]
pass_env = ["RELEASE_TRAIN"]

[tasks.pack]
run = "printf '%s|%s|%s|%s\n' \"$RASP_PACKAGE\" \"$RASP_TASK_ID\" \"$(basename \"$RASP_PACKAGE_DIR\")\" \"$(basename \"$RASP_ROOT\")\" > packed.txt"
workspaces = true
cache = false

[pipelines.release]
tasks = ["stamp", "pack"]
"#;

#[test]
fn a_monorepo_release_pipeline_gives_each_task_its_env_dir_and_cache_rules() {
    let cache = tempfile::tempdir().unwrap();
    let mono = Journey::cached(
        &[
            (
                "package.json",
                "{\"name\":\"shop\",\"private\":true,\"workspaces\":[\"packages/*\"]}\n",
            ),
            (
                "packages/ui/package.json",
                "{\"name\":\"@shop/ui\",\"version\":\"1.0.0\"}\n",
            ),
            (
                "packages/core/package.json",
                "{\"name\":\"@shop/core\",\"version\":\"1.0.0\"}\n",
            ),
            ("tools/VERSION", "v1\n"),
            ("rasp.toml", RELEASE_TASKS),
        ],
        cache.path(),
    );
    let train_a = [("RELEASE_TRAIN", "a")];

    let first = mono.rasp_with(&["run", "release"], &train_a, 0);
    assert!(
        first.contains("✓ pipeline release: 3 passed (0 cached), 0 failed, 0 skipped"),
        "{first}"
    );
    assert_eq!(mono.read("tools/stamp.txt"), "stamp|stamp|beta|tools\n");
    assert_eq!(
        mono.read("packages/ui/packed.txt"),
        "@shop/ui|pack#@shop/ui|ui|repo\n"
    );
    assert_eq!(
        mono.read("packages/core/packed.txt"),
        "@shop/core|pack#@shop/core|core|repo\n"
    );

    let again = mono.rasp_with(&["run", "release"], &train_a, 0);
    assert!(again.contains("✓ stamp cached"), "{again}");
    assert!(
        again.contains("3 passed (1 cached)"),
        "cache = false must rerun pack in every package:\n{again}"
    );

    let new_train = mono.rasp_with(&["run", "release"], &[("RELEASE_TRAIN", "b")], 0);
    assert!(
        new_train.contains("3 passed (0 cached)"),
        "a pass_env variable that changed must rerun stamp:\n{new_train}"
    );

    mono.write(
        "rasp.toml",
        &format!(
            "{RELEASE_TASKS}\n[tasks.bad]\nrun = \"true\"\ncwd = \"tools\"\nworkspaces = true\n"
        ),
    );
    let refused = mono.rasp(&["run", "bad"], 2);
    assert!(
        refused.contains("rasp: task `bad` sets both `cwd` (tools) and `workspaces`; workspace tasks run in each package"),
        "{refused}"
    );
}

struct SignedIndex {
    http: Arc<tiny_http::Server>,
    thread: Option<JoinHandle<()>>,
}

impl SignedIndex {
    fn key() -> Ed25519KeyPair {
        Ed25519KeyPair::from_seed_unchecked(&[9; 32]).unwrap()
    }

    fn start() -> Self {
        let index = json!({
            "schemaVersion": 1,
            "serial": 1,
            "issued": "2026-12-01T00:00:00Z",
            "expires": "2099-01-01T00:00:00Z",
            "packs": {},
        })
        .to_string();
        let envelope = json!({
            "keyId": "test",
            "algorithm": "ed25519",
            "signature": STANDARD.encode(Self::key().sign(index.as_bytes()).as_ref()),
            "index": index,
        })
        .to_string();
        let http = Arc::new(tiny_http::Server::http("127.0.0.1:0").unwrap());
        let server = Arc::clone(&http);
        let thread = std::thread::spawn(move || {
            for request in server.incoming_requests() {
                drop(request.respond(tiny_http::Response::from_string(envelope.clone())));
            }
        });
        Self {
            http,
            thread: Some(thread),
        }
    }

    fn env(&self, home: &Path) -> Vec<(String, String)> {
        vec![
            (
                "RASP_DOCTOR_INDEX_URL".to_owned(),
                format!(
                    "http://127.0.0.1:{}/doctor/v1/index.json",
                    self.http.server_addr().to_ip().unwrap().port()
                ),
            ),
            (
                "RASP_DOCTOR_TEST_KEY".to_owned(),
                STANDARD.encode(Self::key().public_key().as_ref()),
            ),
            ("RASP_HOME".to_owned(), home.to_string_lossy().into_owned()),
        ]
    }
}

impl Drop for SignedIndex {
    fn drop(&mut self) {
        self.http.unblock();
        if let Some(thread) = self.thread.take() {
            thread.join().unwrap();
        }
    }
}

const TEAM_PACK: &str = r#"{"schemaVersion":1,"name":"acme/team","version":"1.0.0","minRasp":"0.1.0","custom":[{"id":"acme/no-legacy-api","pattern":"legacyFetch\\(","message":"Use the v2 client","level":"warn"},{"id":"acme/no-hardcoded-key","pattern":"API_KEY = \"","message":"Read keys from the environment","level":"error"}],"meta":{"acme/no-legacy-api":{"category":"architecture"},"acme/no-hardcoded-key":{"category":"security"}}}
"#;

fn legacy_calls(count: usize) -> String {
    (1..=count).fold(String::new(), |mut text, index| {
        _ = writeln!(
            text,
            "export const load{index} = () => legacyFetch(\"/v1/{index}\");"
        );
        text
    })
}

#[test]
fn ci_scores_one_package_of_a_monorepo_with_its_own_doctor_config() {
    let mono = Journey::new(&[
        ("web/package.json", "{\"name\":\"web\",\"private\":true}\n"),
        ("web/src/api.js", &legacy_calls(7)),
        (
            "web/src/config.js",
            "export const API_KEY = \"sk_live_123\";\n",
        ),
        ("web/packs/team.json", TEAM_PACK),
        (
            "web/rasp.toml",
            "[doctor]\npacks = [\"./packs/team.json\"]\nfail-on = \"warn\"\nmin-score = 90\n",
        ),
        (
            "api/src/handler.js",
            "export function handle(x) {\n  debugger;\n  return x;\n}\n",
        ),
    ]);
    let config = ["--config", "web/rasp.toml"];

    let scored = mono.rasp(&["doctor", config[0], config[1]], 1);
    assert!(
        scored.starts_with("rasp doctor  web  86/100 Good\n"),
        "{scored}"
    );
    assert!(
        scored.contains("gate failed: 8 findings at warn or worse; score 86 is below 90"),
        "[doctor] fail-on and min-score in rasp.toml gate the run without flags:\n{scored}"
    );
    assert!(!scored.contains("handler.js"), "{scored}");
    assert!(
        scored.contains("  2 more from acme/no-legacy-api (--verbose shows all)"),
        "{scored}"
    );
    assert_eq!(
        scored.matches("acme/no-legacy-api\n").count(),
        5,
        "{scored}"
    );

    let every = mono.rasp(&["doctor", config[0], config[1], "--verbose"], 1);
    assert_eq!(every.matches("acme/no-legacy-api\n").count(), 7, "{every}");
    assert!(!every.contains("more from"), "{every}");

    let security = mono.rasp(
        &["doctor", config[0], config[1], "--category", "security"],
        1,
    );
    assert!(
        security.starts_with("rasp doctor  web  86/100 Good\n")
            && security.contains("\nSecurity\n  src/config.js\n"),
        "{security}"
    );
    assert!(security.contains("acme/no-hardcoded-key"), "{security}");
    assert!(!security.contains("\nArchitecture\n"), "{security}");
    assert!(!security.contains("acme/no-legacy-api"), "{security}");

    let listed = mono.rasp(&["doctor", "packs", "list", config[0], config[1]], 0);
    assert!(
        listed.starts_with("acme/team  1.0.0  ./packs/team.json\nNo .rasp/doctor.lock yet; run rasp doctor update to pin these packs\n"),
        "{listed}"
    );

    let index = SignedIndex::start();
    let home = mono.root.parent().unwrap().join("home");
    let env = index.env(&home);
    let env: Vec<(&str, &str)> = env.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let locked = mono.rasp_with(&["doctor", "update", config[0], config[1]], &env, 0);
    assert!(locked.contains("Wrote .rasp/doctor.lock"), "{locked}");
    let lock = mono.read("web/.rasp/doctor.lock");
    assert!(
        lock.contains("name = \"acme/team\"\nversion = \"1.0.0\"\nurl = \"./packs/team.json\"\n"),
        "{lock}"
    );
    assert!(lock.contains("signer = \"local\""), "{lock}");
    assert!(!mono.exists(".rasp/doctor.lock"), "{locked}");

    let ci = mono.rasp_with(
        &["doctor", config[0], config[1], "--format", "json"],
        &[("CI", "1")],
        1,
    );
    assert!(
        ci.contains("rasp doctor: gate failed: 8 findings at warn or worse; score 86 is below 90"),
        "{ci}"
    );
}

fn has_cache_tag(dir: &Path) -> bool {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .any(|entry| {
            let path = entry.path();
            path.file_name().is_some_and(|name| name == "CACHEDIR.TAG")
                || (path.is_dir() && has_cache_tag(&path))
        })
}

#[test]
fn a_ruff_user_keeps_show_settings_extension_and_their_cache_dir() {
    let cache = tempfile::tempdir().unwrap();
    let lab = Journey::cached(
        &[
            (
                "pyproject.toml",
                "[project]\nname = \"lab\"\n\n[tool.ruff]\nline-length = 100\n",
            ),
            ("app.py", "import sys\n"),
            ("notebooks/cell.ipy", "import os\nx=1\n"),
        ],
        cache.path(),
    );

    let ruff_cache = lab.root.parent().unwrap().join("ruff-cache");
    let own = ruff_cache.to_string_lossy().into_owned();
    drop(lab.rasp_with(&["lint", "app.py"], &[("RUFF_CACHE_DIR", own.as_str())], 1));
    assert!(has_cache_tag(&ruff_cache), "RUFF_CACHE_DIR was not used");
    assert!(
        !has_cache_tag(cache.path()),
        "ruff wrote its cache under RASP_CACHE_DIR although RUFF_CACHE_DIR was set"
    );
    drop(lab.rasp(&["lint", "app.py"], 1));
    assert!(
        has_cache_tag(cache.path()),
        "without RUFF_CACHE_DIR rasp keeps ruff's cache with its own"
    );

    let settings = lab.rasp(&["lint", "--show-settings", "app.py"], 0);
    assert!(
        settings.contains("linter.line_length = 100\n"),
        "{settings}"
    );

    let skipped = lab.rasp(&["lint", "notebooks/cell.ipy"], 0);
    assert!(!skipped.contains("cell.ipy"), "{skipped}");
    let mapped = ["--extension", "ipy:python", "notebooks/cell.ipy"];
    let linted = lab.rasp(&["lint", mapped[0], mapped[1], mapped[2]], 1);
    assert!(linted.contains("notebooks/cell.ipy"), "{linted}");
    assert!(linted.contains("ruff/F401"), "{linted}");
    let unformatted = lab.rasp(&["fmt", "--check", mapped[0], mapped[1], mapped[2]], 1);
    assert!(unformatted.contains("cell.ipy"), "{unformatted}");
    drop(lab.rasp(&["fmt", mapped[0], mapped[1], mapped[2]], 0));
    assert_eq!(lab.read("notebooks/cell.ipy"), "import os\n\nx = 1\n");
}

#[cfg(unix)]
fn forward(
    pipe: impl std::io::Read + Send + 'static,
    sender: std::sync::mpsc::Sender<String>,
) -> JoinHandle<()> {
    std::thread::spawn(move || {
        for line in std::io::BufRead::lines(std::io::BufReader::new(pipe)).map_while(Result::ok) {
            if sender.send(line).is_err() {
                break;
            }
        }
    })
}

#[cfg(unix)]
fn wait_for(lines: &std::sync::mpsc::Receiver<String>, needle: &str, seen: &mut String) {
    let deadline = Instant::now() + Duration::from_secs(90);
    while !seen.contains(needle) {
        let left = deadline.saturating_duration_since(Instant::now());
        let Ok(line) = lines.recv_timeout(left) else {
            panic!("no `{needle}` from rasp lint --watch:\n{seen}")
        };
        seen.push_str(&line);
        seen.push('\n');
    }
}

#[cfg(unix)]
#[test]
fn lint_watch_relints_after_an_edit_on_unix_where_ruff_can_clear_a_piped_terminal() {
    let lab = Journey::new(&[("app.py", "import sys\n")]);
    let mut child = lab
        .build(RASP, &["lint", "--watch", "app.py"], &[])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let (sender, lines) = std::sync::mpsc::channel();
    let readers = [
        forward(child.stdout.take().unwrap(), sender.clone()),
        forward(child.stderr.take().unwrap(), sender),
    ];
    let mut seen = String::new();
    wait_for(
        &lines,
        "Found 1 error. Watching for file changes.",
        &mut seen,
    );
    lab.write("app.py", "import sys\nimport json\n");
    wait_for(&lines, "File change detected...", &mut seen);
    wait_for(
        &lines,
        "Found 3 errors. Watching for file changes.",
        &mut seen,
    );
    wait_for(&lines, "`json` imported but unused", &mut seen);
    child.kill().unwrap();
    assert!(!child.wait().unwrap().success());
    for reader in readers {
        reader.join().unwrap();
    }
}

fn python_row(out: &str) -> Vec<u64> {
    out.lines()
        .find(|line| line.trim_start().starts_with("Python "))
        .unwrap_or_else(|| panic!("no Python row:\n{out}"))
        .split_whitespace()
        .skip(1)
        .map(|cell| cell.parse().unwrap())
        .collect()
}

fn age(journey: &Journey, path: &str, days: u64) {
    std::fs::File::options()
        .write(true)
        .open(journey.root.join(path))
        .unwrap()
        .set_modified(std::time::SystemTime::now() - Duration::from_secs(days * 86_400))
        .unwrap();
}

const DOCSTRING: &str =
    "def total():\n    \"\"\"Doc line one.\n\n    Doc line two.\n    \"\"\"\n    return 1\n";

#[test]
fn housekeeping_in_a_busy_repo_follows_the_loc_files_schema_env_and_hook_settings() {
    let repo = Journey::new(&[
        (".gitignore", "generated/\n"),
        ("src/.ignore", "local.py\n"),
        ("src/app.py", DOCSTRING),
        ("generated/gen.py", "x = 1\n"),
        ("src/local.py", "y = 2\n"),
        ("parent.py", "z = 3\n"),
        ("notes.weird", "data\n"),
        (
            "schemas/app.json",
            "{\"type\":\"object\",\"properties\":{\"port\":{\"type\":\"integer\"}},\"required\":[\"port\"]}\n",
        ),
        (
            "config/app.json",
            "{\"$schema\":\"../schemas/app.json\",\"port\":\"80\"}\n",
        ),
        (
            "fixtures/broken.json",
            "{\"$schema\":\"../schemas/app.json\"}\n",
        ),
        (".env", "PORT=8080\nDEBUG_TOOLBAR=1\n"),
        ("config/env.example", "PORT=\n"),
    ]);
    std::fs::write(repo.root.parent().unwrap().join(".ignore"), "parent.py\n").unwrap();

    let counted = repo.rasp(&["loc", "-t", "Python"], 0);
    assert_eq!(python_row(&counted), [1, 6, 6, 0, 0], "{counted}");
    let verbose = repo.rasp(&["loc", "-v"], 0);
    assert!(verbose.contains("Unknown extension: weird"), "{verbose}");
    for (key, row) in [
        ("no_ignore", [4, 9, 9, 0, 0]),
        ("no_ignore_dot", [3, 8, 8, 0, 0]),
        ("no_ignore_vcs", [2, 7, 7, 0, 0]),
        ("no_ignore_parent", [2, 7, 7, 0, 0]),
        ("treat_doc_strings_as_comments", [1, 6, 2, 4, 0]),
    ] {
        repo.write("rasp.toml", &format!("[loc]\n{key} = true\n"));
        let counted = repo.rasp(&["loc", "-t", "Python"], 0);
        assert_eq!(python_row(&counted), row, "[loc] {key}:\n{counted}");
    }

    repo.write("rasp.toml", "");
    age(&repo, "notes.weird", 30);
    age(&repo, "src/app.py", 30);
    repo.write("fresh.txt", "new\n");
    let recent = repo.rasp(&["files", "--changed-after", "1day"], 0);
    assert!(recent.lines().any(|line| line == "fresh.txt"), "{recent}");
    assert!(
        !recent.contains("notes.weird") && !recent.contains("app.py"),
        "{recent}"
    );
    let as_glob = repo.command(RASP, &["files", "--glob", "app\\.py$"]);
    assert!(as_glob.out.trim().is_empty(), "{}", as_glob.out);
    let as_regex = repo.rasp(&["files", "--glob", "--regex", "app\\.py$"], 0);
    assert_eq!(as_regex.trim(), "src/app.py");

    let validated = repo.rasp(&["schema", "validate"], 1);
    assert!(
        validated.contains("config/app.json") && validated.contains("fixtures/broken.json"),
        "{validated}"
    );
    repo.write("rasp.toml", "[schema]\nexclude = [\"fixtures/**\"]\n");
    let excluded = repo.rasp(&["schema", "validate"], 1);
    assert!(excluded.contains("config/app.json"), "{excluded}");
    assert!(!excluded.contains("fixtures/broken.json"), "{excluded}");
    repo.write("rasp.toml", "[schema]\ndiscover = false\n");
    let undiscovered = repo.rasp(&["schema", "validate"], 0);
    assert!(undiscovered.contains("✓ no problems"), "{undiscovered}");

    let env = "[env]\nexample = \"config/env.example\"\n\n[env.vars.PORT]\ntype = \"int\"\n";
    repo.write("rasp.toml", env);
    let strict = repo.rasp(&["env", "check"], 0);
    assert!(
        strict.contains("DEBUG_TOOLBAR is not declared in the env schema  env-unknown"),
        "{strict}"
    );
    assert!(
        strict.contains("DEBUG_TOOLBAR is set here but missing from config/env.example"),
        "{strict}"
    );
    repo.write(
        "rasp.toml",
        &env.replace("[env]\n", "[env]\nallow_extra = true\n"),
    );
    let relaxed = repo.rasp(&["env", "check"], 0);
    assert!(!relaxed.contains("env-unknown"), "{relaxed}");
    assert!(
        relaxed.contains("missing from config/env.example"),
        "{relaxed}"
    );

    repo.write("notes.md", "Ship it \u{2014} today.\n");
    for forced in ["FORCE_COLOR", "CLICOLOR_FORCE"] {
        let colored = repo.rasp_with(
            &["check", "notes.md"],
            &[("NO_COLOR", ""), (forced, "1")],
            0,
        );
        assert!(
            colored.contains("\u{1b}["),
            "{forced} did not force colour through a pipe:\n{colored}"
        );
        let plain = repo.rasp_with(&["check", "notes.md"], &[(forced, "1")], 0);
        assert!(
            !plain.contains("\u{1b}["),
            "NO_COLOR must win over {forced}:\n{plain}"
        );
    }
}

#[test]
fn a_pre_commit_formatter_restages_its_fixes_unless_stage_fixed_is_off() {
    let hooks =
        "[[hooks.pre-commit.commands]]\nrun = \"rasp fmt {staged_files}\"\nglob = \"*.json\"\n";
    let repo = Journey::new(&[("rasp.toml", &format!("[hooks.pre-commit]\n\n{hooks}"))]);
    drop(repo.rasp(&["hooks", "install"], 0));

    repo.write("on.json", "{\"a\":1,\n\"b\":[1,2]}\n");
    let restaged = repo.commit("add on", 0);
    assert!(restaged.contains("restaged 1 fixed file"), "{restaged}");
    assert_eq!(repo.committed("on.json"), "{ \"a\": 1, \"b\": [1, 2] }\n");
    repo.clean();

    repo.write(
        "rasp.toml",
        &format!("[hooks.pre-commit]\nstage_fixed = false\n\n{hooks}"),
    );
    drop(repo.commit("turn restaging off", 0));
    repo.write("off.json", "{\"c\":1,\n\"d\":2}\n");
    let kept = repo.commit("add off", 0);
    assert!(!kept.contains("restaged"), "{kept}");
    assert_eq!(repo.committed("off.json"), "{\"c\":1,\n\"d\":2}\n");
    assert_eq!(repo.git_ok(&["status", "--porcelain"]), " M off.json\n");
    drop(repo.git_ok(&["checkout", "--", "off.json"]));

    repo.write(
        "rasp.toml",
        &format!("[hooks.pre-commit]\nstage_fixed = false\n\n{hooks}stage_fixed = true\n"),
    );
    drop(repo.commit("restage this command only", 0));
    repo.write("again.json", "{\"e\":1,\n\"f\":2}\n");
    let overridden = repo.commit("add again", 0);
    assert!(overridden.contains("restaged 1 fixed file"), "{overridden}");
    assert_eq!(repo.committed("again.json"), "{ \"e\": 1, \"f\": 2 }\n");
}

type Visits = Arc<Mutex<Vec<(String, Instant, Instant)>>>;

fn answer_slowly(request: tiny_http::Request, visits: &Visits) {
    let started = Instant::now();
    let path = request.url().to_owned();
    let pause = if path.starts_with("/slow") { 3000 } else { 300 };
    std::thread::sleep(Duration::from_millis(pause));
    visits.lock().unwrap().push((path, started, Instant::now()));
    drop(request.respond(tiny_http::Response::empty(200)));
}

struct SlowSite {
    http: Arc<tiny_http::Server>,
    visits: Visits,
    thread: Option<JoinHandle<()>>,
}

impl SlowSite {
    fn start() -> Self {
        let http = Arc::new(tiny_http::Server::http("127.0.0.1:0").unwrap());
        let visits: Visits = Arc::default();
        let thread = {
            let (server, visits) = (Arc::clone(&http), Arc::clone(&visits));
            std::thread::spawn(move || {
                for request in server.incoming_requests() {
                    let visits = Arc::clone(&visits);
                    drop(std::thread::spawn(move || answer_slowly(request, &visits)));
                }
            })
        };
        Self {
            http,
            visits,
            thread: Some(thread),
        }
    }

    fn link(&self, path: &str) -> String {
        format!(
            "http://127.0.0.1:{}{path}",
            self.http.server_addr().to_ip().unwrap().port()
        )
    }

    fn take(&self) -> Vec<(String, Instant, Instant)> {
        let mut visits = std::mem::take(&mut *self.visits.lock().unwrap());
        visits.sort_by_key(|visit| visit.1);
        visits
    }
}

impl Drop for SlowSite {
    fn drop(&mut self) {
        self.http.unblock();
        if let Some(thread) = self.thread.take() {
            thread.join().unwrap();
        }
    }
}

fn overlaps(visits: &[(String, Instant, Instant)]) -> bool {
    visits.windows(2).any(|pair| pair[1].1 < pair[0].2)
}

fn unavailable(out: &str) -> bool {
    let missing = out.contains("could not be installed") || out.contains("is not installed");
    assert!(
        !missing || std::env::var_os("CI").is_none(),
        "CI must have every tool this journey needs:\n{out}"
    );
    missing
}

const BRANCH_CLONE: &str = "#ifdef SHOP_BUILD\nint pick(int x) {\n  int a;\n  if (x) {\n    a = 1;\n  } else {\n    a = 1;\n  }\n  return a;\n}\n#endif\nint main(void) { return 0; }\n";

#[test]
fn link_checks_and_clang_tidy_follow_their_lint_settings() {
    let site = SlowSite::start();
    let round = |name: &str| {
        ["a", "b", "c"]
            .iter()
            .fold(String::from("# Links\n\n"), |mut text, page| {
                _ = writeln!(
                    text,
                    "- [{page}]({})",
                    site.link(&format!("/{name}/{page}"))
                );
                text
            })
    };
    let repo = Journey::new(&[
        (
            "docs/slow.md",
            &format!("# Slow\n\n- [slow]({})\n", site.link("/slow")),
        ),
        ("main.c", BRANCH_CLONE),
    ]);
    let compile = |define: &str| {
        format!(
            "[{{\"directory\":{},\"command\":\"cc {define} -c main.c\",\"file\":\"main.c\"}}]\n",
            serde_json::to_string(&repo.root.to_string_lossy()).unwrap()
        )
    };
    repo.write("build-debug/compile_commands.json", &compile(""));
    repo.write(
        "build-release/compile_commands.json",
        &compile("-DSHOP_BUILD"),
    );

    let links = "[lint.links]\nonline = true\nmax_retries = 0\n";
    repo.write("rasp.toml", &format!("{links}timeout = 1\n"));
    let timed_out = repo.command(RASP, &["lint", "docs/slow.md"]);
    if unavailable(&timed_out.out) {
        return;
    }
    assert_eq!(timed_out.code, Some(1), "{}", timed_out.out);
    assert!(timed_out.out.contains("/slow"), "{}", timed_out.out);
    repo.write("rasp.toml", &format!("{links}timeout = 10\n"));
    drop(repo.rasp(&["lint", "docs/slow.md"], 0));
    drop(site.take());

    repo.write("docs/links.md", &round("default"));
    drop(repo.rasp(&["lint", "docs/links.md"], 0));
    assert!(
        overlaps(&site.take()),
        "the default settings check one host's links together"
    );
    repo.write("rasp.toml", &format!("{links}max_concurrency = 1\n"));
    repo.write("docs/links.md", &round("single"));
    drop(repo.rasp(&["lint", "docs/links.md"], 0));
    let one_at_a_time = site.take();
    assert_eq!(one_at_a_time.len(), 3, "{one_at_a_time:?}");
    assert!(
        !overlaps(&one_at_a_time),
        "max_concurrency = 1 overlapped: {one_at_a_time:?}"
    );
    repo.write(
        "rasp.toml",
        &format!("{links}host_concurrency = 1\nhost_request_interval = \"500ms\"\n"),
    );
    repo.write("docs/links.md", &round("spaced"));
    drop(repo.rasp(&["lint", "docs/links.md"], 0));
    let spaced = site.take();
    assert!(
        !overlaps(&spaced),
        "host_concurrency = 1 overlapped: {spaced:?}"
    );
    assert!(
        spaced
            .windows(2)
            .all(|pair| pair[1].1.duration_since(pair[0].1) >= Duration::from_millis(450)),
        "host_request_interval was not kept: {spaced:?}"
    );

    repo.write("rasp.toml", "");
    let discovered = repo.command(RASP, &["lint", "main.c"]);
    if unavailable(&discovered.out) {
        return;
    }
    assert_eq!(
        discovered.code,
        Some(0),
        "build-debug comes first and leaves SHOP_BUILD undefined:\n{}",
        discovered.out
    );
    repo.write(
        "rasp.toml",
        "[lint.cpp]\ncompile_commands = \"build-release\"\n",
    );
    let release = repo.command(RASP, &["lint", "main.c"]);
    assert!(
        release
            .out
            .contains("if with identical then and else branches  clang-tidy/bugprone-branch-clone"),
        "{}",
        release.out
    );
    repo.write(
        "rasp.toml",
        "[lint.cpp]\ncompile_commands = \"build-missing\"\n",
    );
    let missing = repo.command(RASP, &["lint", "main.c"]);
    assert!(
        missing.out.contains("no compile_commands.json in"),
        "{}",
        missing.out
    );
}

fn section<'a>(out: &'a str, title: &str) -> Vec<&'a str> {
    out.lines()
        .skip_while(|line| !line.starts_with(title))
        .skip(1)
        .take_while(|line| !line.starts_with("Unused "))
        .map(|line| line.split_whitespace().next().unwrap_or_default())
        .collect()
}

#[test]
fn a_js_workspace_cleans_up_dead_code_one_issue_type_and_package_at_a_time() {
    let shop = Journey::new(&[
        (
            "package.json",
            "{\"name\":\"shop\",\"private\":true,\"workspaces\":[\"packages/*\"]}\n",
        ),
        (
            "packages/web/package.json",
            "{\"name\":\"@shop/web\",\"version\":\"1.0.0\",\"main\":\"src/index.js\",\"dependencies\":{\"left-pad\":\"1.3.0\"}}\n",
        ),
        (
            "packages/web/src/index.js",
            "import { used } from \"./util.js\";\nexport const entry = used;\n",
        ),
        (
            "packages/web/src/util.js",
            "export const used = 1;\nexport const unusedWeb = 2;\n",
        ),
        ("packages/web/src/orphan.js", "export const orphan = 1;\n"),
        (
            "packages/api/package.json",
            "{\"name\":\"@shop/api\",\"version\":\"1.0.0\",\"main\":\"src/index.js\",\"dependencies\":{\"is-even\":\"1.0.0\"}}\n",
        ),
        (
            "packages/api/src/index.js",
            "import { helper } from \"./lib.js\";\nexport const api = helper;\n",
        ),
        (
            "packages/api/src/lib.js",
            "export const helper = 1;\nexport const unusedApi = 2;\n",
        ),
    ]);

    let all = shop.rasp(&["deadcode"], 1);
    assert_eq!(
        section(&all, "Unused files (1)"),
        ["packages/web/src/orphan.js"],
        "{all}"
    );
    assert_eq!(
        section(&all, "Unused dependencies (2)"),
        ["is-even", "left-pad"],
        "{all}"
    );
    assert_eq!(
        section(&all, "Unused exports (2)"),
        ["unusedApi", "unusedWeb"],
        "{all}"
    );

    let web = shop.rasp(&["deadcode", "-W", "@shop/web"], 1);
    assert_eq!(
        section(&web, "Unused dependencies (1)"),
        ["left-pad"],
        "{web}"
    );
    assert_eq!(section(&web, "Unused exports (1)"), ["unusedWeb"], "{web}");
    assert!(!web.contains("api"), "{web}");

    for (flags, only) in [
        (&["--dependencies"][..], "Unused dependencies (2)"),
        (&["--exports"][..], "Unused exports (2)"),
        (&["--files"][..], "Unused files (1)"),
        (&["--include", "files"][..], "Unused files (1)"),
    ] {
        let args: Vec<&str> = std::iter::once("deadcode")
            .chain(flags.iter().copied())
            .collect();
        let narrowed = shop.rasp(&args, 1);
        assert_eq!(
            narrowed
                .lines()
                .filter(|line| line.starts_with("Unused "))
                .collect::<Vec<_>>(),
            [only],
            "{flags:?}:\n{narrowed}"
        );
    }
    let without_files = shop.rasp(&["deadcode", "--exclude", "files"], 1);
    assert!(!without_files.contains("Unused files"), "{without_files}");
    assert!(
        without_files.contains("Unused exports (2)"),
        "{without_files}"
    );

    let entries = shop.rasp(
        &["deadcode", "--include-entry-exports", "-W", "@shop/api"],
        1,
    );
    assert_eq!(
        section(&entries, "Unused exports (2)"),
        ["api", "unusedApi"],
        "{entries}"
    );

    let stats = shop.rasp(&["deadcode", "--stats"], 1);
    assert!(stats.contains("files in 3 workspaces"), "{stats}");
    assert!(stats.contains("5 issues in"), "{stats}");
}

#[test]
fn a_python_service_tunes_dead_code_and_reads_its_virtualenv() {
    let service = Journey::new(&[
        (
            "pyproject.toml",
            "[project]\nname = \"svc\"\nversion = \"0.1.0\"\ndependencies = [\"acme-imaging\"]\n",
        ),
        (
            "svc/app.py",
            "import pytest\nfrom PIL import Image\n\n\n@pytest.fixture\ndef client():\n    return Image\n\n\ndef handle_refund():\n    return 1\n\n\ndef stale_helper():\n    return 2\n\n\nprint(Image)\n",
        ),
        ("legacy/old.py", "def old_report():\n    return 3\n"),
    ]);
    let venv = service.root.parent().unwrap().join("venv");
    let dist = venv.join("lib/python3.12/site-packages/acme_imaging-1.0.dist-info");
    std::fs::create_dir_all(&dist).unwrap();
    std::fs::write(
        dist.join("METADATA"),
        "Metadata-Version: 2.1\nName: acme-imaging\nVersion: 1.0\n",
    )
    .unwrap();
    std::fs::write(dist.join("top_level.txt"), "PIL\n").unwrap();

    let found = service.rasp(&["deadcode", "--lang", "python"], 1);
    for name in ["old_report", "client", "handle_refund", "stale_helper"] {
        assert!(
            found.contains(&format!("unused function '{name}'")),
            "{found}"
        );
    }
    assert!(
        found.contains("DEP001 'PIL' imported but missing from the dependency definitions"),
        "{found}"
    );
    assert!(
        found.contains("DEP002 'acme-imaging' defined as a dependency but not used"),
        "{found}"
    );

    for (flag, value, gone) in [
        ("--ignore-names", "handle_*", "handle_refund"),
        ("--ignore-decorators", "@pytest.fixture", "'client'"),
        ("--exclude-path", "*/legacy/*", "old_report"),
    ] {
        let tuned = service.rasp(&["deadcode", "--lang", "python", flag, value], 1);
        assert!(!tuned.contains(gone), "{flag} {value}:\n{tuned}");
        assert!(tuned.contains("stale_helper"), "{flag} {value}:\n{tuned}");
    }

    let venv = venv.to_string_lossy().into_owned();
    let resolved = service.rasp_with(
        &["deadcode", "--lang", "python"],
        &[("VIRTUAL_ENV", venv.as_str())],
        1,
    );
    assert!(!resolved.contains("'PIL'"), "{resolved}");
    assert!(!resolved.contains("acme-imaging"), "{resolved}");
    assert!(resolved.contains("DEP001 'pytest'"), "{resolved}");
}

fn reference(var: &str, name: &str) -> Option<PathBuf> {
    let names = if cfg!(windows) {
        vec![format!("{name}.cmd"), format!("{name}.exe")]
    } else {
        vec![name.to_owned()]
    };
    let found = std::env::var_os(var).map(PathBuf::from).or_else(|| {
        std::env::var_os("PATH").and_then(|paths| {
            std::env::split_paths(&paths)
                .flat_map(|dir| names.iter().map(move |name| dir.join(name)))
                .find(|path| path.is_file())
        })
    });
    assert!(
        found.is_some() || std::env::var_os("CI").is_none(),
        "CI must install {name} and set {var}, so this journey never passes by skipping"
    );
    found
}

fn prettier_write(prettier: &Path, dir: &Path, config: Option<&str>, files: &[(String, &str)]) {
    std::fs::create_dir_all(dir).unwrap();
    for (name, text) in files {
        std::fs::write(dir.join(name), text).unwrap();
    }
    let flags: &[&str] = config.map_or(&["--no-config", "--write"], |config| {
        std::fs::write(dir.join(".prettierrc"), config).unwrap();
        &["--write"]
    });
    let out = Command::new(prettier)
        .args(flags)
        .args(files.iter().map(|(name, _)| name))
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn check_against_prettier(
    repo: &Journey,
    prettier: &Path,
    prettierrc: &str,
    files: &[(String, &str)],
) {
    let scratch = repo.root.parent().unwrap();
    let (wanted, plain) = (
        scratch.join("prettier-configured"),
        scratch.join("prettier-plain"),
    );
    drop(std::fs::remove_dir_all(&wanted));
    drop(std::fs::remove_dir_all(&plain));
    prettier_write(prettier, &wanted, Some(prettierrc), files);
    prettier_write(prettier, &plain, None, files);
    for (name, text) in files {
        repo.write(name, text);
    }
    drop(repo.rasp(&["fmt"], 0));
    for (name, _) in files {
        let want = std::fs::read(wanted.join(name)).unwrap();
        assert_ne!(
            want,
            std::fs::read(plain.join(name)).unwrap(),
            "{name} does not exercise its option"
        );
        assert_eq!(
            String::from_utf8_lossy(&std::fs::read(repo.root.join(name)).unwrap()),
            String::from_utf8_lossy(&want),
            "{name} differs from prettier"
        );
    }
}

const PRETTIER_OPTIONS: &[(&str, &str, &str, &str, &str)] = &[
    (
        "single_quote",
        "singleQuote",
        "true",
        "js",
        "const a = \"x\";\n",
    ),
    (
        "jsx_single_quote",
        "jsxSingleQuote",
        "true",
        "jsx",
        "const e = <a b=\"c\" />;\n",
    ),
    (
        "quote_props",
        "quoteProps",
        "\"consistent\"",
        "js",
        "const o = { a: 1, \"b-c\": 2 };\n",
    ),
    (
        "bracket_spacing",
        "bracketSpacing",
        "false",
        "js",
        "const o = { a: 1 };\n",
    ),
    (
        "bracket_same_line",
        "bracketSameLine",
        "true",
        "jsx",
        "const e = (\n  <div className=\"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\" id=\"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb\">\n    text\n  </div>\n);\n",
    ),
    (
        "object_wrap",
        "objectWrap",
        "\"collapse\"",
        "js",
        "const o = {\n  a: 1 };\n",
    ),
    (
        "arrow_parens",
        "arrowParens",
        "\"avoid\"",
        "js",
        "const f = (x) => x;\n",
    ),
    (
        "prose_wrap",
        "proseWrap",
        "\"always\"",
        "md",
        "This paragraph is long enough that prose wrap always has to break it somewhere past eighty columns wide.\n",
    ),
    (
        "end_of_line",
        "endOfLine",
        "\"crlf\"",
        "ts",
        "const a = 1;\nconst b = 2;\n",
    ),
    (
        "use_tabs",
        "useTabs",
        "true",
        "mjs",
        "function f() {\n  return 1;\n}\n",
    ),
    (
        "html_whitespace_sensitivity",
        "htmlWhitespaceSensitivity",
        "\"ignore\"",
        "html",
        "<div><span>   text   </span><span>more</span></div>\n",
    ),
    (
        "vue_indent_script_and_style",
        "vueIndentScriptAndStyle",
        "true",
        "vue",
        "<template><p>hi</p></template>\n<script>\nexport default {};\n</script>\n",
    ),
    (
        "embedded_language_formatting",
        "embeddedLanguageFormatting",
        "\"off\"",
        "markdown",
        "# T\n\n```js\nconst   a=1\n```\n",
    ),
    (
        "single_attribute_per_line",
        "singleAttributePerLine",
        "true",
        "tsx",
        "const e = <a b=\"1\" c=\"2\" />;\n",
    ),
    (
        "experimental_operator_position",
        "experimentalOperatorPosition",
        "\"start\"",
        "cjs",
        "const total = firstValueInTheSum + secondValueInTheSum + thirdValueInTheSum + fourthValueInTheSum;\n",
    ),
];

#[test]
fn a_team_moving_off_prettier_keeps_every_option_from_its_prettierrc() {
    let Some(prettier) = reference("RASP_PARITY_PRETTIER", "prettier") else {
        return;
    };
    let repo = Journey::new(&[("rasp.toml", "")]);
    let mut toml = String::from("[fmt]\n");
    let mut prettierrc = Vec::new();
    let mut files = Vec::new();
    for (key, camel, value, ext, text) in PRETTIER_OPTIONS {
        _ = writeln!(toml, "{key} = {value}");
        prettierrc.push(format!("{camel:?}: {value}"));
        files.push((format!("{key}.{ext}"), *text));
    }
    repo.write("rasp.toml", &toml);
    check_against_prettier(
        &repo,
        &prettier,
        &format!("{{{}}}", prettierrc.join(", ")),
        &files,
    );
}

#[test]
fn per_language_fmt_sections_and_pragmas_match_prettier_overrides() {
    let Some(prettier) = reference("RASP_PARITY_PRETTIER", "prettier") else {
        return;
    };
    let repo = Journey::new(&[("rasp.toml", "")]);
    repo.write(
        "rasp.toml",
        "[fmt.css]\ntab_width = 4\n\n[fmt.html]\nprint_width = 40\n\n[fmt.graphql]\nbracket_spacing = false\n\n[fmt.toml]\nprint_width = 20\n",
    );
    let overrides = "{\"overrides\": [{\"files\": \"*.css\", \"options\": {\"tabWidth\": 4}}, {\"files\": \"*.html\", \"options\": {\"printWidth\": 40}}, {\"files\": \"*.graphql\", \"options\": {\"bracketSpacing\": false}}]}";
    let files = [
        (
            "site.css".to_owned(),
            "a{color:red;}\nb{margin:0;padding:0}\n",
        ),
        (
            "page.html".to_owned(),
            "<div><p>A paragraph that runs well past forty columns of width.</p></div>\n",
        ),
        (
            "query.graphql".to_owned(),
            "query { user(where: {id: 1}) { name } }\n",
        ),
    ];
    repo.write("untouched.js", "function f() {\nreturn 1;\n}\n");
    repo.write(
        "tools.toml",
        "[t]\nlist = [\"alpha\", \"beta\", \"gamma\", \"delta\"]\n",
    );
    check_against_prettier(&repo, &prettier, overrides, &files);
    assert_eq!(
        repo.read("untouched.js"),
        "function f() {\n  return 1;\n}\n"
    );
    assert_eq!(
        repo.read("tools.toml"),
        "[t]\nlist = [\n  \"alpha\",\n  \"beta\",\n  \"gamma\",\n  \"delta\",\n]\n"
    );

    repo.write("rasp.toml", "[fmt]\nrequire_pragma = true\n");
    repo.write("tagged.js", "/** @format */\nconst   a=1\n");
    repo.write("untagged.js", "const   b=2\n");
    drop(repo.rasp(&["fmt", "tagged.js", "untagged.js"], 0));
    assert_eq!(repo.read("tagged.js"), "/** @format */\nconst a = 1;\n");
    assert_eq!(repo.read("untagged.js"), "const   b=2\n");

    repo.write(
        "rasp.toml",
        "[fmt]\nexperimental_ternaries = true\ninsert_pragma = true\n",
    );
    repo.write(
        "pick.js",
        "const animal = isBird ? \"bird\" : isCat ? \"cat\" : \"unknown creature in the tree\";\n",
    );
    let warned = repo.rasp(&["fmt", "pick.js"], 0);
    assert!(
        warned.contains(
            "option `experimentalTernaries` is not supported by the oxc formatter and was ignored"
        ),
        "{warned}"
    );
    assert!(
        warned.contains("option `insertPragma` is not supported and was ignored"),
        "{warned}"
    );
    assert!(
        !repo.read("pick.js").contains("@format"),
        "{}",
        repo.read("pick.js")
    );
}

const SCRIPT: &str =
    "foo() {\necho   \"a\"\n}\nif [ -n \"$x\" ]; then\n  echo hi\nfi\ny=1     # keep\n";

const JAVA: &str = "package a;\n\n/**\n * Doc   with   spaces.\n *   indented\n */\nclass A {\n  String s = \"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb\";\n}\n";

#[test]
fn shell_and_java_formatter_settings_reach_shfmt_and_google_java_format() {
    let repo = Journey::new(&[("run.sh", SCRIPT)]);
    let plain = repo.command(RASP, &["fmt", "run.sh"]);
    if unavailable(&plain.out) {
        return;
    }
    assert_eq!(
        repo.read("run.sh"),
        "foo() {\n\techo \"a\"\n}\nif [ -n \"$x\" ]; then\n\techo hi\nfi\ny=1 # keep\n"
    );
    for (key, want) in [
        (
            "keep_padding",
            "foo() {\n\techo \"a\"\n}\nif [ -n \"$x\" ]; then\n\techo hi\nfi\ny=1     # keep\n",
        ),
        (
            "func_next_line",
            "foo()\n{\n\techo \"a\"\n}\nif [ -n \"$x\" ]; then\n\techo hi\nfi\ny=1 # keep\n",
        ),
        (
            "minify",
            "foo(){\necho \"a\"\n}\nif [ -n \"$x\" ];then\necho hi\nfi\ny=1\n",
        ),
    ] {
        repo.write("rasp.toml", &format!("[fmt.shell]\n{key} = true\n"));
        repo.write("run.sh", SCRIPT);
        drop(repo.rasp(&["fmt", "run.sh"], 0));
        assert_eq!(repo.read("run.sh"), want, "[fmt.shell] {key}");
    }

    let Some(gjf) = reference("RASP_PARITY_GOOGLE_JAVA_FORMAT", "google-java-format") else {
        return;
    };
    let official = |flags: &[&str]| {
        let mut child = Command::new(&gjf)
            .args(flags)
            .arg("-")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(JAVA.as_bytes())
            .unwrap();
        String::from_utf8(child.wait_with_output().unwrap().stdout).unwrap()
    };
    let full = official(&[]);
    for (key, flag) in [
        ("format_javadoc", "--skip-javadoc-formatting"),
        ("reflow_long_strings", "--skip-reflowing-long-strings"),
    ] {
        repo.write("rasp.toml", &format!("[fmt.java]\n{key} = false\n"));
        repo.write("A.java", JAVA);
        let ran = repo.command(RASP, &["fmt", "A.java"]);
        if unavailable(&ran.out) {
            return;
        }
        let want = official(&[flag]);
        assert_ne!(want, full, "{key} does not change this sample");
        assert_eq!(
            repo.read("A.java"),
            want,
            "[fmt.java] {key} = false differs from {flag}"
        );
    }
}

const NEXT_INTL: &str = "{\"name\":\"shop\",\"dependencies\":{\"next-intl\":\"3.0.0\"}}\n";

#[test]
fn a_product_team_scopes_i18n_checks_to_its_locales_keys_and_code() {
    let app = Journey::new(&[
        ("package.json", NEXT_INTL),
        (
            "messages/en.json",
            "{\"brand\": {\"name\": \"Acme Cloud\"}, \"home\": {\"title\": \"Welcome\", \"Bad_Key\": \"Oops\"}, \"cli\": {\"usage\": \"Run it\"}}\n",
        ),
        (
            "messages/de.json",
            "{\"brand\": {\"name\": \"Acme Cloud\"}, \"home\": {\"title\": \"Willkommen\", \"Bad_Key\": \"Hoppla\"}, \"cli\": {\"usage\": \"Ausführen\"}}\n",
        ),
        (
            "messages/fr.json",
            "{\"brand\": {\"name\": \"Acme Cloud\"}}\n",
        ),
        ("legacy/messages/en.json", "{\"old\": \"Old\"}\n"),
        ("legacy/messages/de.json", "{}\n"),
        (
            "src/Home.jsx",
            "import { useTranslations } from \"next-intl\";\nexport function Home() {\n  const t = useTranslations();\n  return <h1>{t(\"home.title\")}{t(\"brand.name\")}{t(\"home.Bad_Key\")}</h1>;\n}\n",
        ),
        (
            "scripts/cli.js",
            "const t = (k) => k;\nconsole.log(t(\"cli.usage\"));\n",
        ),
    ]);
    let check = |config: &str, code: i32| {
        app.write("rasp.toml", config);
        app.rasp(&["i18n", "check"], code)
    };

    let all = check("", 1);
    for finding in [
        "de is missing `old`",
        "`old` is not used in code",
        "fr is missing `home.title`",
        "`brand.name`: translation is identical to the source text",
    ] {
        assert!(all.contains(finding), "{finding}:\n{all}");
    }
    assert!(
        !all.contains("key-naming") && !all.contains("`cli.usage` is not used"),
        "{all}"
    );

    let german = check("[i18n]\nlocales = [\"de\"]\n", 1);
    assert!(
        !german.contains("fr is missing") && !german.contains("\n  fr "),
        "{german}"
    );
    let current = check("[i18n]\nexclude = [\"legacy/**\"]\n", 1);
    assert!(!current.contains("legacy/"), "{current}");
    let branded = check("[i18n]\nallow-untranslated-keys = [\"brand.*\"]\n", 1);
    assert!(
        !branded.contains("`brand.name`: translation is identical"),
        "{branded}"
    );
    let patterned = check("[i18n]\nkey-pattern = \"^[a-z][A-Za-z0-9.]*$\"\n", 1);
    assert!(
        patterned.contains(
            "key `home.Bad_Key` does not match key-pattern `^[a-z][A-Za-z0-9.]*$`  i18n/key-naming"
        ),
        "{patterned}"
    );
    let unscanned = check("[i18n.usage]\nenabled = false\n", 1);
    assert!(!unscanned.contains("is not used in code"), "{unscanned}");
    let app_only = check("[i18n.usage]\ninclude = [\"src/**\"]\n", 1);
    assert!(
        app_only.contains("`cli.usage` is not used in code"),
        "{app_only}"
    );
    let clean = check(
        "[i18n]\nlocales = [\"de\"]\nexclude = [\"legacy/**\"]\nallow-untranslated-keys = [\"brand.*\"]\n",
        0,
    );
    assert!(clean.contains("100.0%"), "{clean}");
}

const FORM: &str = "export function Form() {\n  return (\n    <form>\n      <p>Save your changes</p>\n      <p>TODO wire this up</p>\n      <TextField helperText=\"Pick a strong password\" placeholder=\"Password\" />\n    </form>\n  );\n}\n";

#[test]
fn extracting_hardcoded_jsx_follows_attributes_ignores_and_the_catalog() {
    let app = Journey::new(&[
        ("package.json", NEXT_INTL),
        ("messages/en.json", "{\"home\": {\"title\": \"Welcome\"}}\n"),
        (
            "messages/de.json",
            "{\"home\": {\"title\": \"Willkommen\"}}\n",
        ),
        ("src/Form.jsx", FORM),
        (
            "src/legacy/Old.jsx",
            "export function Old() {\n  return <p>Legacy banner text</p>;\n}\n",
        ),
    ]);
    let found = app.rasp(&["i18n", "extract"], 0);
    assert!(found.contains("4 hardcoded strings in 2 files"), "{found}");
    assert!(!found.contains("helperText"), "{found}");

    let tuned = "[i18n.extract]\nattributes = [\"helperText\"]\nignore = [\"src/legacy/**\"]\nignore-text = [\"^TODO\"]\n";
    app.write("rasp.toml", tuned);
    let found = app.rasp(&["i18n", "extract"], 0);
    assert!(
        found.contains("helperText=\"Pick a strong password\"  -> form.pickAStrongPassword"),
        "{found}"
    );
    assert!(
        !found.contains("Legacy banner") && !found.contains("TODO"),
        "{found}"
    );
    assert!(found.contains("3 hardcoded strings in 1 file"), "{found}");

    app.write(
        "rasp.toml",
        &format!("{tuned}catalog = \"messages/forms.en.json\"\n"),
    );
    let written = app.rasp(
        &["i18n", "extract", "--write", "--function", "translate"],
        0,
    );
    assert!(
        written.contains("added 3 keys to messages/forms.en.json"),
        "{written}"
    );
    let form = app.read("src/Form.jsx");
    assert!(
        form.contains("<p>{translate(\"form.saveYourChanges\")}</p>"),
        "{form}"
    );
    assert!(
        form.contains("helperText={translate(\"form.pickAStrongPassword\")}"),
        "{form}"
    );
    assert!(form.contains("<p>TODO wire this up</p>"), "{form}");
    let catalog: Value = serde_json::from_str(&app.read("messages/forms.en.json")).unwrap();
    assert_eq!(catalog["form"]["password"], "Password", "{catalog}");
    assert_eq!(
        app.read("messages/en.json"),
        "{\"home\": {\"title\": \"Welcome\"}}\n"
    );

    app.write(
        "src/Banner.jsx",
        "export function Banner() {\n  return <p>Free shipping today</p>;\n}\n",
    );
    let flagged = app.rasp(
        &[
            "i18n",
            "extract",
            "--write",
            "--catalog",
            "messages/banner.en.json",
        ],
        0,
    );
    assert!(
        flagged.contains("added 1 key to messages/banner.en.json"),
        "{flagged}"
    );
    assert!(
        app.read("messages/banner.en.json")
            .contains("\"freeShippingToday\": \"Free shipping today\"")
    );
    assert!(
        !app.read("messages/forms.en.json")
            .contains("freeShippingToday")
    );

    app.write(
        "src/Promo.jsx",
        "export function Promo() {\n  return <p>Half price shoes</p>;\n}\n",
    );
    let nested = app
        .build(RASP, &["i18n", "extract", "--write"], &[])
        .current_dir(app.root.join("src"))
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&nested.stdout);
    assert!(
        nested.status.success(),
        "{said}{}",
        String::from_utf8_lossy(&nested.stderr)
    );
    assert!(
        said.contains("added 1 key to messages/forms.en.json"),
        "{said}"
    );
    assert!(
        app.read("messages/forms.en.json")
            .contains("\"halfPriceShoes\": \"Half price shoes\"")
    );
    assert!(!app.exists("src/messages/forms.en.json"));
}

#[cfg(unix)]
const CATALOG: &str = "{\"sourceLanguage\":\"en\",\"strings\":{\
\"Cancel\":{\"localizations\":{\"fr\":{\"stringUnit\":{\"state\":\"translated\",\"value\":\"Annuler\"}}}},\
\"Done\":{\"localizations\":{\"fr\":{\"stringUnit\":{\"state\":\"needs_review\",\"value\":\"Fini\"}}}},\
\"Leave the workspace\":{\"localizations\":{\"fr\":{\"stringUnit\":{\"state\":\"translated\",\"value\":\"Leave the workspace\"}}}},\
\"Settings\":{},\"Workspace\":{}},\"version\":\"1.0\"}\n";

#[cfg(unix)]
const SCRIPT_AGENT: &str = "n=$(ls prompts 2>/dev/null | wc -l | tr -d ' ')\nmkdir -p prompts\ncat > \"prompts/$n.txt\"\nprintf '%s\\n' '```json' '{\"fr\": {\"Localizable:Done\": \"Terminé\", \"Localizable:Leave the workspace\": \"Quitter la salle\", \"Localizable:Settings\": \"Réglages\", \"Localizable:Workspace\": \"Workspace\"}}' '```'\n";

#[cfg(unix)]
#[test]
fn translating_through_a_script_agent_batches_and_filters_keys_on_unix_where_the_agent_is_a_shell_script()
 {
    let app = Journey::new(&[
        ("Localizable.xcstrings", CATALOG),
        ("agent.sh", SCRIPT_AGENT),
        (
            "glossary.txt",
            "Workspace = keep in English\n# not a term\nSettings: use Réglages\n",
        ),
    ]);
    let agents = "[i18n.translate.agents.fake]\ncommand = [\"sh\", \"agent.sh\"]\nstdin = true\n\n[i18n.translate.agents.other]\ncommand = [\"sh\", \"agent.sh\"]\n";
    let translate = |settings: &str, flags: &[&str]| {
        app.write(
            "rasp.toml",
            &format!("[i18n.translate]\n{settings}\n{agents}"),
        );
        app.write("Localizable.xcstrings", CATALOG);
        drop(std::fs::remove_dir_all(app.root.join("prompts")));
        let args: Vec<&str> = ["i18n", "translate", "--yes"]
            .iter()
            .chain(flags)
            .copied()
            .collect();
        let out = app.rasp(&args, 0);
        let prompts = std::fs::read_dir(app.root.join("prompts")).map_or(0, Iterator::count);
        (out, prompts)
    };

    app.write("rasp.toml", agents);
    let listed = app.rasp(&["i18n", "translate", "--list-agents"], 0);
    assert!(
        listed.lines().any(|line| line.starts_with("fake  ")),
        "{listed}"
    );
    assert!(
        listed.lines().any(|line| line.starts_with("other  ")),
        "{listed}"
    );

    let (out, prompts) = translate("agent = \"fake\"\nglossary-file = \"glossary.txt\"", &[]);
    assert!(out.contains("asking fake for 3 keys (1/1)"), "{out}");
    assert!(out.contains("wrote 3 translations in 1 file"), "{out}");
    assert_eq!(prompts, 1);
    let prompt = app.read("prompts/0.txt");
    assert!(
        prompt.contains("- Workspace: keep in English")
            && prompt.contains("- Settings: use Réglages"),
        "{prompt}"
    );
    assert!(
        !prompt.contains("not a term") && !prompt.contains("Leave the workspace"),
        "{prompt}"
    );
    assert!(prompt.contains("\"reason\": \"fuzzy\""), "{prompt}");

    let (out, _) = translate("agent = \"fake\"", &["--skip-fuzzy"]);
    assert!(out.contains("asking fake for 2 keys"), "{out}");
    assert!(
        app.read("Localizable.xcstrings")
            .contains("\"value\" : \"Fini\"")
    );
    let (out, _) = translate("agent = \"fake\"", &["--include-untranslated"]);
    assert!(out.contains("asking fake for 4 keys"), "{out}");
    assert!(
        app.read("Localizable.xcstrings")
            .contains("Quitter la salle")
    );

    let (out, prompts) = translate("agent = \"fake\"\nbatch-size = 1", &[]);
    assert!(out.contains("asking fake for 1 key (3/3)"), "{out}");
    assert!(out.contains("wrote 3 translations in 1 file"), "{out}");
    assert_eq!(prompts, 3);
    drop(app.rasp(&["i18n", "check", "--no-usage"], 0));
    let (out, prompts) = translate(
        "agent = \"fake\"\nbatch-size = 1",
        &["--agent", "other", "--batch-size", "2"],
    );
    assert!(
        out.contains("asking other for 2 keys (1/2)")
            && out.contains("asking other for 1 key (2/2)"),
        "{out}"
    );
    assert_eq!(prompts, 2);
}

const SHOP_PAGE: &str = "<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<title>Shop</title>\n<meta name=\"description\" content=\"A shop\">\n<link rel=\"stylesheet\" href=\"/site.css\">\n<link rel=\"preload\" href=\"/fonts/brand.woff2\" as=\"font\" type=\"font/woff2\" crossorigin>\n</head>\n<body><main><h1>Shop</h1><img src=\"/hero.png\" alt=\"Hero\" width=\"10\" height=\"10\"></main></body>\n</html>\n";

fn built_shop() -> Journey {
    let shop = Journey::new(&[("dist/index.html", SHOP_PAGE)]);
    for (path, size) in [
        ("dist/hero.png", 120_000),
        ("dist/og/card.png", 60_000),
        ("dist/fonts/brand.woff2", 90_000),
    ] {
        let path = shop.root.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, vec![7_u8; size]).unwrap();
    }
    shop.write("dist/site.css", &"a{color:red}".repeat(6000));
    shop
}

#[test]
fn a_static_site_audit_follows_its_asset_limits_and_exclusions() {
    let shop = built_shop();
    let audit = |config: &str| {
        shop.write("rasp.toml", config);
        shop.rasp(&["audit", "web", "dist", "--static-only"], 0)
    };

    let default = audit("");
    assert!(default.contains("render-blocking-css 1 blocking stylesheet(s) in <head> total 70.3 KB, over the 50.0 KB limit"), "{default}");
    assert!(!default.contains("large-asset"), "{default}");

    let limited = audit(
        "[audit.web.static.limits]\nimage = \"100 KB\"\nstylesheet = \"50 KB\"\nfont = \"80 KB\"\nblocking-css = \"60 KB\"\n",
    );
    for line in [
        "large-asset font dist/fonts/brand.woff2 is 87.9 KB, over the 80.0 KB limit",
        "large-asset image dist/hero.png is 117.2 KB, over the 100.0 KB limit",
        "large-asset stylesheet dist/site.css is 70.3 KB, over the 50.0 KB limit",
        "total 70.3 KB, over the 60.0 KB limit",
    ] {
        assert!(limited.contains(line), "{line}:\n{limited}");
    }
    assert!(!limited.contains("og/card.png"), "{limited}");

    let strict = "[audit.web.static.limits]\nimage = \"50 KB\"\n";
    let cards = audit(strict);
    assert!(
        cards.contains("dist/og/card.png is 58.6 KB, over the 50.0 KB limit"),
        "{cards}"
    );
    let excluded = audit(&format!(
        "[audit.web.static]\nexclude = [\"og/**\"]\n\n{strict}"
    ));
    assert!(
        !excluded.contains("og/card.png") && excluded.contains("dist/hero.png"),
        "{excluded}"
    );
    shop.write("rasp.toml", "[audit.web.static]\nenabled = false\n");
    let off = shop.rasp(&["audit", "web", "dist", "--static-only"], 2);
    assert!(off.contains("--static-only has nothing to do"), "{off}");
}

#[cfg(unix)]
const FAKE_LIGHTHOUSE: &str = r#"#!/bin/sh
. "$0.env"
while IFS= read -r line; do
url=$(printf '%s' "$line" | sed 's/.*"url":"\([^"]*\)".*/\1/')
ff=mobile; perf=0.95
case "$line" in *'"desktop":true'*) ff=desktop; perf=0.97 ;; esac
echo "$url $ff" >> "$FAKE_LOG"
tr -d '\n' <<JSON
{"report":{"lighthouseVersion":"13.9.0","finalDisplayedUrl":"$url","categories":{"performance":{"score":$perf},"accessibility":{"score":0.9},"best-practices":{"score":0.92},"seo":{"score":1}},
"audits":{"largest-contentful-paint":{"numericValue":${FAKE_LCP:-1200}},"cumulative-layout-shift":{"numericValue":${FAKE_CLS:-0.05}},"total-blocking-time":{"numericValue":150},"first-contentful-paint":{"numericValue":900},"speed-index":{"numericValue":1500},
"network-requests":{"details":{"items":[{"url":"$url","resourceType":"Document","transferSize":2048}]}}}}}
JSON
echo
done
"#;

#[cfg(unix)]
#[test]
fn lighthouse_budgets_per_form_factor_and_metric_regressions_gate_a_release_on_unix_where_the_fake_lighthouse_is_a_shell_script()
 {
    use std::os::unix::fs::PermissionsExt as _;

    let shop = built_shop();
    let fake = shop.root.parent().unwrap().join("fake-lighthouse");
    std::fs::write(&fake, FAKE_LIGHTHOUSE).unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    shop.write("fake-chrome", "");
    let log = shop.root.parent().unwrap().join("lighthouse.log");
    let (fake, log) = (
        fake.to_string_lossy().into_owned(),
        log.to_string_lossy().into_owned(),
    );
    let lighthouse = |config: &str, args: &[&str], extra: &[(&str, &str)], code: i32| {
        shop.write(
            "rasp.toml",
            &format!("{config}\n[audit.web.static]\nenabled = false\n"),
        );
        drop(std::fs::remove_file(&log));
        let values: String = std::iter::once(&("FAKE_LOG", log.as_str()))
            .chain(extra)
            .map(|(name, value)| format!("{name}='{value}'\n"))
            .collect::<Vec<_>>()
            .concat();
        std::fs::write(format!("{fake}.env"), values).unwrap();
        let env = [("RASP_LIGHTHOUSE", fake.as_str())];
        let all: Vec<&str> = [
            "audit",
            "web",
            "--no-cache",
            "--chrome",
            "fake-chrome",
            "--runs",
            "1",
        ]
        .iter()
        .chain(args)
        .copied()
        .collect();
        let out = shop.rasp_with(&all, &env, code);
        (out, std::fs::read_to_string(&log).unwrap_or_default())
    };

    let (out, runs) = lighthouse(
        "[audit.web]\njobs = 1\nurls = [\"https://shop.example/\", \"https://shop.example/cart\"]\nform-factors = [\"mobile\"]\n",
        &[],
        &[],
        0,
    );
    assert_eq!(
        runs,
        "https://shop.example/ mobile\nhttps://shop.example/cart mobile\n"
    );
    assert!(
        out.contains("✓ 2 pages, 0 budget or regression failure(s)"),
        "{out}"
    );

    let budgets = "[audit.web]\ndir = \"dist\"\n\n[audit.web.budgets]\naccessibility = 0.95\nbest-practices = 0.95\ncls = 0.1\ntbt = 100\nfcp = 800\nsi = 1400\n\n[audit.web.budgets.desktop]\nperformance = 0.96\n";
    let (out, runs) = lighthouse(budgets, &["--format", "github"], &[("FAKE_CLS", "0.2")], 1);
    assert_eq!(
        runs.lines().count(),
        4,
        "each failure is measured once more: {runs}"
    );
    for form_factor in ["mobile", "desktop"] {
        for failure in [
            "accessibility score 90 is below the budget 95",
            "best practices score 92 is below the budget 95",
            "CLS 0.200 is over the budget 0.100",
            "TBT 150 ms is over the budget 100 ms",
            "FCP 900 ms is over the budget 800 ms",
            "Speed Index 1500 ms is over the budget 1400 ms",
        ] {
            assert!(
                out.contains(&format!("::/ [{form_factor}] {failure}")),
                "{form_factor} {failure}:\n{out}"
            );
        }
    }
    assert!(
        !out.contains("performance score"),
        "97 is inside the desktop budget of 96:\n{out}"
    );
    let (out, _) = lighthouse(
        &budgets.replace("performance = 0.96", "performance = 0.98"),
        &[],
        &[],
        1,
    );
    assert!(
        out.contains("performance score 97 is below the budget 98"),
        "{out}"
    );
    assert!(
        !out.contains("performance score 95"),
        "the desktop budget held mobile to it:\n{out}"
    );

    let mobile = "[audit.web]\ndir = \"dist\"\nform-factors = [\"mobile\"]\n";
    drop(lighthouse(mobile, &["--update-baseline"], &[], 0));
    let slower = [("FAKE_LCP", "1380"), ("FAKE_CLS", "0.2")];
    let (out, _) = lighthouse(mobile, &[], &slower, 1);
    assert!(
        out.contains("LCP regressed from 1200 ms to 1380 ms"),
        "{out}"
    );
    assert!(out.contains("CLS regressed from 0.050 to 0.200"), "{out}");
    let (out, _) = lighthouse(
        &format!("{mobile}\n[audit.web.regression]\nmetric = 0.2\n"),
        &[],
        &slower,
        1,
    );
    assert!(
        !out.contains("LCP regressed"),
        "a 15% slower LCP is inside metric = 0.2:\n{out}"
    );
    assert!(out.contains("CLS regressed"), "{out}");
}
