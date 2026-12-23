use std::path::Path;
use std::process::{Command, Output};
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

type Calls = Arc<Mutex<Vec<(String, String, Value)>>>;

fn github() -> (String, Calls) {
    let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let api = format!("http://{}", server.server_addr().to_ip().unwrap());
    let calls = Calls::default();
    let log = Arc::clone(&calls);
    drop(std::thread::spawn(move || {
        let mut comment = Value::Null;
        for mut request in server.incoming_requests() {
            let mut text = String::new();
            drop(request.as_reader().read_to_string(&mut text));
            let body: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
            let method = request.method().to_string();
            let url = request.url().to_owned();
            let reply = match (method.as_str(), url.split('?').next().unwrap()) {
                ("GET", "/repos/acme/shop/commits/abc123/pulls") => json!([
                    {"number": 6, "state": "closed", "head": {"sha": "abc123", "repo": {"full_name": "acme/shop"}}, "base": {"repo": {"full_name": "acme/shop"}}},
                    {"number": 7, "state": "open", "head": {"sha": "abc123", "repo": {"full_name": "acme/shop"}}, "base": {"repo": {"full_name": "acme/shop"}}}
                ]),
                ("GET", "/repos/acme/shop/issues/7/comments") if comment.is_null() => json!([]),
                ("GET", "/repos/acme/shop/issues/7/comments") => json!([comment]),
                ("POST", "/repos/acme/shop/issues/7/comments") => {
                    comment = json!({"id": 100, "body": body["body"], "user": {"type": "Bot"}, "html_url": "https://github.test/7#100"});
                    comment.clone()
                }
                ("PATCH", "/repos/acme/shop/issues/comments/100") => {
                    comment["body"] = body["body"].clone();
                    comment.clone()
                }
                ("POST" | "PATCH", check) if check.starts_with("/repos/acme/shop/check-runs") => {
                    json!({"id": 5, "html_url": "https://github.test/runs/5"})
                }
                _ => json!({"message": "Not Found"}),
            };
            log.lock().unwrap().push((method, url, body));
            drop(request.respond(tiny_http::Response::from_string(reply.to_string())));
        }
    }));
    (api, calls)
}

fn site(root: &Path, title: &str) {
    std::fs::create_dir_all(root.join(".git")).unwrap();
    std::fs::create_dir_all(root.join("dist")).unwrap();
    std::fs::write(root.join("rasp.toml"), "[audit.web]\ndir = \"dist\"\n").unwrap();
    std::fs::write(
        root.join("dist/index.html"),
        format!("<!doctype html>\n<html lang=\"en\"><head><meta name=\"viewport\" content=\"width=device-width\">{title}</head></html>\n"),
    )
    .unwrap();
}

fn audit(root: &Path, api: &str, event: &str, payload: &Value) -> Output {
    let path = root.join("event.json");
    std::fs::write(&path, payload.to_string()).unwrap();
    Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["audit", "web", "--static-only", "--post", "github"])
        .current_dir(root)
        .env("NO_COLOR", "1")
        .env("GITHUB_API_URL", api)
        .env("GITHUB_REPOSITORY", "acme/shop")
        .env("GITHUB_SHA", "abc123")
        .env("GITHUB_EVENT_NAME", event)
        .env("GITHUB_EVENT_PATH", &path)
        .env("GITHUB_TOKEN", "test-token")
        .env("GITHUB_WORKSPACE", root)
        .env("GITHUB_STEP_SUMMARY", root.join("summary.md"))
        .env_remove("RASP_GITHUB_TOKEN")
        .env_remove("RASP_CHECK_NAME")
        .output()
        .unwrap()
}

fn sent(calls: &Calls, method: &str, part: &str) -> Vec<Value> {
    calls
        .lock()
        .unwrap()
        .iter()
        .filter(|(m, url, _)| m == method && url.contains(part))
        .map(|(_, _, body)| body.clone())
        .collect()
}

#[test]
fn a_preview_deployment_posts_to_the_open_pull_request_and_edits_its_comment() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let (api, calls) = github();
    site(&root, "");
    let event = json!({"deployment_status": {"state": "success"}, "deployment": {"sha": "abc123"}});
    let first = audit(&root, &api, "deployment_status", &event);
    let stderr = String::from_utf8_lossy(&first.stderr).into_owned();
    assert_eq!(first.status.code(), Some(1), "{stderr}");
    let posted = sent(&calls, "POST", "/issues/7/comments");
    assert_eq!(posted.len(), 1, "{stderr}");
    let body = posted[0]["body"].as_str().unwrap();
    assert!(body.starts_with("<!-- rasp-audit -->"), "{body}");
    assert!(body.contains("document-title"), "{body}");
    let checks = sent(&calls, "POST", "/check-runs");
    assert_eq!(checks[0]["head_sha"], "abc123");
    assert_eq!(checks[0]["conclusion"], "failure");
    assert_eq!(
        checks[0]["output"]["annotations"][0]["path"],
        "dist/index.html"
    );
    site(&root, "<title>Shop</title>");
    let second = audit(&root, &api, "deployment_status", &event);
    assert_eq!(second.status.code(), Some(0));
    assert_eq!(sent(&calls, "POST", "/issues/7/comments").len(), 1);
    let edited = sent(&calls, "PATCH", "/issues/comments/100");
    assert!(
        !edited[0]["body"]
            .as_str()
            .unwrap()
            .contains("document-title")
    );
    assert!(
        std::fs::read_to_string(root.join("summary.md"))
            .unwrap()
            .contains("rasp audit")
    );
}

#[test]
fn a_fork_gets_no_comment_and_the_run_still_counts() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let (api, calls) = github();
    site(&root, "<title>Shop</title>");
    let event = json!({"pull_request": {"number": 7, "head": {"sha": "abc123", "repo": {"full_name": "someone/shop"}}, "base": {"repo": {"full_name": "acme/shop"}}}});
    let output = audit(&root, &api, "pull_request", &event);
    assert_eq!(output.status.code(), Some(0));
    assert!(calls.lock().unwrap().is_empty());
    assert!(String::from_utf8_lossy(&output.stdout).contains("comes from a fork"));
}
