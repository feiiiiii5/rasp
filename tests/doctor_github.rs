use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use serde_json::{Value, json};

#[derive(Debug, Clone)]
struct Call {
    method: String,
    url: String,
    body: Value,
}

#[derive(Default)]
struct State {
    calls: Vec<Call>,
    comments: Vec<Value>,
    refuse_comments: bool,
}

struct GitHub {
    http: Arc<tiny_http::Server>,
    state: Arc<Mutex<State>>,
    api: String,
    thread: Option<JoinHandle<()>>,
}

fn respond(
    state: &mut State,
    api: &str,
    method: &str,
    url: &str,
    body: &Value,
) -> (u16, Value, Option<String>) {
    let comments = "/repos/acme/shop/issues/7/comments";
    match (method, url) {
        (_, url) if url.starts_with(comments) && state.refuse_comments => (
            403,
            json!({"message": "Resource not accessible by integration"}),
            None,
        ),
        ("GET", url) if url.starts_with(comments) && url.contains("page=2") => {
            (200, Value::Array(state.comments.clone()), None)
        }
        ("GET", url) if url.starts_with(comments) => (
            200,
            json!([{"id": 1, "body": "<!-- rasp-doctor -->\nquoted by a person", "user": {"type": "User"}}]),
            Some(format!(
                "<{api}{comments}?per_page=100&page=2>; rel=\"next\""
            )),
        ),
        ("POST", url) if url == comments => {
            let id = 100 + state.comments.len();
            let comment = json!({
                "id": id,
                "body": body["body"],
                "user": {"type": "Bot"},
                "html_url": format!("https://github.com/acme/shop/pull/7#issuecomment-{id}"),
            });
            state.comments.push(comment.clone());
            (201, comment, None)
        }
        ("PATCH", url) if url.starts_with("/repos/acme/shop/issues/comments/") => {
            let id: u64 = url.rsplit('/').next().unwrap().parse().unwrap();
            let found = state
                .comments
                .iter_mut()
                .find(|comment| comment["id"] == id)
                .unwrap();
            found["body"] = body["body"].clone();
            (200, found.clone(), None)
        }
        ("POST", "/repos/acme/shop/check-runs") => (
            201,
            json!({"id": 5, "html_url": "https://github.com/acme/shop/runs/5"}),
            None,
        ),
        ("PATCH", "/repos/acme/shop/check-runs/5") => (200, json!({"id": 5}), None),
        _ => (404, json!({"message": "Not Found"}), None),
    }
}

impl GitHub {
    fn start() -> Self {
        let http = Arc::new(tiny_http::Server::http("127.0.0.1:0").unwrap());
        let api = format!(
            "http://127.0.0.1:{}",
            http.server_addr().to_ip().unwrap().port()
        );
        let state: Arc<Mutex<State>> = Arc::default();
        let thread = {
            let (http, state, api) = (Arc::clone(&http), Arc::clone(&state), api.clone());
            std::thread::spawn(move || {
                for mut request in http.incoming_requests() {
                    let mut text = String::new();
                    drop(request.as_reader().read_to_string(&mut text));
                    let body: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
                    let method = request.method().to_string().to_uppercase();
                    let url = request.url().to_owned();
                    let mut locked = state.lock().unwrap();
                    locked.calls.push(Call {
                        method: method.clone(),
                        url: url.clone(),
                        body: body.clone(),
                    });
                    let (status, reply, link) = respond(&mut locked, &api, &method, &url, &body);
                    drop(locked);
                    let mut response = tiny_http::Response::from_string(reply.to_string())
                        .with_status_code(status);
                    if let Some(link) = link {
                        response = response
                            .with_header(tiny_http::Header::from_bytes("Link", link).unwrap());
                    }
                    drop(request.respond(response));
                }
            })
        };
        Self {
            http,
            state,
            api,
            thread: Some(thread),
        }
    }

    fn calls(&self) -> Vec<Call> {
        self.state.lock().unwrap().calls.clone()
    }

    fn comments(&self) -> Vec<Value> {
        self.state.lock().unwrap().comments.clone()
    }

    fn writes(&self, method: &str, url: &str) -> Vec<Call> {
        self.calls()
            .into_iter()
            .filter(|call| call.method == method && call.url == url)
            .collect()
    }
}

impl Drop for GitHub {
    fn drop(&mut self) {
        self.http.unblock();
        if let Some(thread) = self.thread.take() {
            thread.join().unwrap();
        }
    }
}

fn git(root: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .args(["-c", "user.name=demo", "-c", "user.email=demo@example.com"])
        .args(args)
        .current_dir(root)
        .env_remove("GIT_DIR")
        .env_remove("GIT_INDEX_FILE")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

fn write(root: &Path, path: &str, text: &str) {
    let path = root.join(path);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

struct Pr {
    _dir: tempfile::TempDir,
    root: PathBuf,
    base: String,
    head: String,
    summary: PathBuf,
    event: PathBuf,
}

const OLD: &str = "export function old() {\n  debugger;\n  return 1;\n}\n";
const CART: &str = "export function total(items) {\n  debugger;\n  return items.length;\n}\n";

fn pull_request(added: &str) -> Pr {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap().join("shop");
    std::fs::create_dir_all(&root).unwrap();
    write(&root, "package.json", r#"{ "name": "shop" }"#);
    write(
        &root,
        "rasp.toml",
        "[doctor]\npacks = [\"rasp/strict@^1\"]\n",
    );
    write(&root, "src/cart.js", CART);
    write(&root, "src/old.js", OLD);
    drop(git(&root, &["init", "-q", "-b", "main"]));
    drop(git(&root, &["config", "core.autocrlf", "false"]));
    drop(git(&root, &["add", "-A"]));
    drop(git(&root, &["commit", "-q", "-m", "base"]));
    let base = git(&root, &["rev-parse", "HEAD"]);
    drop(git(&root, &["checkout", "-q", "-b", "feature"]));
    drop(git(&root, &["mv", "src/cart.js", "src/basket.js"]));
    write(
        &root,
        "src/old.js",
        "export function old() {\n  return 1;\n}\n",
    );
    write(&root, "src/added.js", added);
    drop(git(&root, &["add", "-A"]));
    drop(git(&root, &["commit", "-q", "-m", "change"]));
    let head = git(&root, &["rev-parse", "HEAD"]);
    drop(git(&root, &["checkout", "-q", "--detach", &base]));
    drop(git(
        &root,
        &["merge", "-q", "--no-ff", "-m", "merge", "feature"],
    ));
    let summary = dir.path().join("summary.md");
    let event = dir.path().join("event.json");
    Pr {
        _dir: dir,
        root,
        base,
        head,
        summary,
        event,
    }
}

impl Pr {
    fn event(&self, head_repo: &str) {
        std::fs::write(
            &self.event,
            json!({
                "pull_request": {
                    "number": 7,
                    "head": {"sha": self.head, "repo": {"full_name": head_repo}},
                    "base": {"repo": {"full_name": "acme/shop"}},
                }
            })
            .to_string(),
        )
        .unwrap();
    }

    fn doctor(&self, github: &GitHub, token: bool, args: &[&str]) -> Output {
        let mut command = Command::new(env!("CARGO_BIN_EXE_rasp"));
        _ = command
            .arg("doctor")
            .args(args)
            .current_dir(&self.root)
            .env("NO_COLOR", "1")
            .env("RASP_HOME", self.root.join("no-such-home"))
            .env("GITHUB_API_URL", &github.api)
            .env("GITHUB_REPOSITORY", "acme/shop")
            .env("GITHUB_EVENT_PATH", &self.event)
            .env("GITHUB_EVENT_NAME", "pull_request")
            .env("GITHUB_BASE_REF", "main")
            .env("GITHUB_STEP_SUMMARY", &self.summary)
            .env("GITHUB_SERVER_URL", "https://github.com")
            .env("GITHUB_RUN_ID", "42")
            .env("GITHUB_WORKSPACE", &self.root)
            .env_remove("GITHUB_TOKEN")
            .env_remove("RASP_CHECK_NAME")
            .env_remove("RASP_OFFLINE")
            .env_remove("CI")
            .env_remove("GITHUB_ACTIONS");
        if token {
            _ = command.env("RASP_GITHUB_TOKEN", "test-token");
        } else {
            _ = command.env_remove("RASP_GITHUB_TOKEN");
        }
        command.output().unwrap()
    }

    fn summary(&self) -> String {
        std::fs::read_to_string(&self.summary).unwrap_or_default()
    }
}

fn text(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

fn short(sha: &str) -> String {
    sha.chars().take(7).collect()
}

fn code(output: &Output) -> Option<i32> {
    output.status.code()
}

const DEBUGGER: &str = "export function added() {\n  debugger;\n}\n";

#[test]
fn a_pull_request_gets_one_comment_edited_in_place_and_a_check_run_per_push() {
    let github = GitHub::start();
    let pr = pull_request(DEBUGGER);
    pr.event("acme/shop");
    let first = pr.doctor(&github, true, &["--post", "github", "--format", "json"]);
    assert_eq!(code(&first), Some(0), "{}", text(&first));
    let report: Value = serde_json::from_slice(&first.stdout).unwrap();
    assert_eq!(report["base"]["ref"], "main");
    assert_eq!(report["base"]["sha"], pr.base.as_str());
    let status = |path: &str| -> Vec<String> {
        report["findings"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|f| f["path"] == path && f["rule"] == "eslint/no-debugger")
            .map(|f| f["status"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(status("src/added.js"), ["new"]);
    assert_eq!(
        status("src/basket.js"),
        ["existing"],
        "a renamed file keeps its findings"
    );
    assert_eq!(report["fixed"][0]["path"], "src/old.js");
    assert_eq!(report["summary"]["fixed"], 1);

    let comments = "/repos/acme/shop/issues/7/comments";
    assert_eq!(github.writes("POST", comments).len(), 1);
    let check = github.writes("POST", "/repos/acme/shop/check-runs");
    assert_eq!(check.len(), 1);
    assert_eq!(check[0].body["name"], "rasp doctor");
    assert_eq!(check[0].body["head_sha"], pr.head.as_str());
    assert_eq!(check[0].body["conclusion"], "success");
    let title = check[0].body["output"]["title"].as_str().unwrap();
    assert!(title.contains("1 new error"), "{title}");
    assert!(
        title.contains("the gate counts new findings and this PR's score"),
        "{title}"
    );
    let annotated: Vec<&str> = check[0].body["output"]["annotations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["path"].as_str().unwrap())
        .collect();
    assert!(
        annotated.iter().all(|path| *path == "src/added.js"),
        "{annotated:?}"
    );

    let body = github.comments()[0]["body"].as_str().unwrap().to_owned();
    assert!(
        body.starts_with("<!-- rasp-doctor -->\n## rasp doctor: "),
        "{body}"
    );
    assert!(
        body.contains(&format!("against main @ {}", short(&pr.base))),
        "{body}"
    );
    assert!(body.contains(&format!("[`src/added.js:2`](https://github.com/acme/shop/blob/{}/src/added.js#L2) **error** `eslint/no-debugger`", pr.head)), "{body}");
    assert!(!body.contains("basket.js"), "{body}");
    assert!(body.contains("1 finding fixed by this PR."), "{body}");

    let second = pr.doctor(&github, true, &["--post", "github", "--fail-on", "error"]);
    assert_eq!(
        code(&second),
        Some(1),
        "a new error fails the gate: {}",
        text(&second)
    );
    assert_eq!(
        github.writes("POST", comments).len(),
        1,
        "no second comment"
    );
    let edits = github.writes("PATCH", "/repos/acme/shop/issues/comments/100");
    assert_eq!(edits.len(), 1, "{:?}", github.calls());
    assert_eq!(github.comments().len(), 1);
    let checks = github.writes("POST", "/repos/acme/shop/check-runs");
    assert_eq!(checks.len(), 2);
    assert_eq!(checks[1].body["conclusion"], "failure");
    assert_eq!(pr.summary().matches("<!-- rasp-doctor -->").count(), 2);
}

#[test]
fn old_errors_alone_pass_the_gate_and_a_clean_pr_gets_a_short_comment() {
    let github = GitHub::start();
    let pr = pull_request("export const added = 1;\n");
    pr.event("acme/shop");
    let output = pr.doctor(&github, true, &["--post", "github", "--fail-on", "error"]);
    assert_eq!(code(&output), Some(0), "{}", text(&output));
    let body = github.comments()[0]["body"].as_str().unwrap().to_owned();
    let lines: Vec<&str> = body.lines().collect();
    assert_eq!(lines.len(), 4, "{body}");
    assert!(lines[1].starts_with("## rasp doctor: "), "{body}");
    assert!(lines[1].contains("against main @ "), "{body}");
    assert_eq!(lines[3], "No new findings. 1 finding fixed by this PR.");
    let plain = pr.doctor(&github, false, &["--fail-on", "error"]);
    assert_eq!(
        code(&plain),
        Some(1),
        "without a base every error counts: {}",
        text(&plain)
    );
}

#[test]
fn a_fork_or_a_missing_token_gets_the_job_summary_and_a_notice() {
    let github = GitHub::start();
    let pr = pull_request(DEBUGGER);
    pr.event("someone/shop");
    let fork = pr.doctor(&github, true, &["--post", "github", "--fail-on", "error"]);
    assert_eq!(
        code(&fork),
        Some(1),
        "the gate still decides: {}",
        text(&fork)
    );
    assert!(
        text(&fork).contains("::notice title=rasp doctor::this pull request comes from a fork"),
        "{}",
        text(&fork)
    );
    assert!(
        text(&fork).contains("::error file=src/added.js,line=2"),
        "{}",
        text(&fork)
    );
    assert!(
        !text(&fork).contains("file=src/basket.js"),
        "{}",
        text(&fork)
    );
    assert!(github.calls().is_empty(), "{:?}", github.calls());
    assert!(pr.summary().contains("src/added.js:2"), "{}", pr.summary());

    pr.event("acme/shop");
    let none = pr.doctor(&github, false, &["--post", "github"]);
    assert_eq!(code(&none), Some(0), "{}", text(&none));
    assert!(
        text(&none).contains("::notice title=rasp doctor::no GitHub token"),
        "{}",
        text(&none)
    );
    assert!(github.calls().is_empty(), "{:?}", github.calls());
}

#[test]
fn a_refused_comment_still_leaves_the_check_run_and_the_exit_code() {
    let github = GitHub::start();
    github.state.lock().unwrap().refuse_comments = true;
    let pr = pull_request(DEBUGGER);
    pr.event("acme/shop");
    let output = pr.doctor(&github, true, &["--post", "github"]);
    assert_eq!(code(&output), Some(0), "{}", text(&output));
    assert!(text(&output).contains("could not post the pull request comment (HTTP 403); give the token pull-requests: write"), "{}", text(&output));
    assert_eq!(
        github.writes("POST", "/repos/acme/shop/check-runs").len(),
        1
    );
}

#[test]
fn many_new_findings_are_capped_with_a_link_to_the_job_summary() {
    let github = GitHub::start();
    let many = (0..55).fold(String::new(), |mut text, i| {
        _ = writeln!(text, "export function f{i}() {{\n  debugger;\n}}");
        text
    });
    let pr = pull_request(&many);
    pr.event("acme/shop");
    let output = pr.doctor(&github, true, &["--post", "github"]);
    assert_eq!(code(&output), Some(0), "{}", text(&output));
    let body = github.comments()[0]["body"].as_str().unwrap().to_owned();
    assert_eq!(
        body.matches("**error** `eslint/no-debugger`").count(),
        50,
        "{body}"
    );
    assert!(body.contains("And 5 more new findings in the [job summary](https://github.com/acme/shop/actions/runs/42)."), "{body}");
    assert_eq!(
        pr.summary()
            .matches("**error** `eslint/no-debugger`")
            .count(),
        55
    );
}

#[test]
fn an_explicit_base_works_without_github() {
    let github = GitHub::start();
    let pr = pull_request(DEBUGGER);
    let output = pr.doctor(
        &github,
        false,
        &["--base", "HEAD^1", "--format", "markdown"],
    );
    assert_eq!(code(&output), Some(0), "{}", text(&output));
    let body = String::from_utf8_lossy(&output.stdout);
    assert!(
        body.contains(&format!("against HEAD^1 @ {}", short(&pr.base))),
        "{body}"
    );
    assert!(body.contains("- `src/added.js:2` **error**"), "{body}");
    let missing = pr.doctor(&github, false, &["--base", "no-such-ref"]);
    assert_eq!(code(&missing), Some(2), "{}", text(&missing));
    assert!(
        text(&missing).contains("no-such-ref is not a commit"),
        "{}",
        text(&missing)
    );
    assert!(github.calls().is_empty());
}
