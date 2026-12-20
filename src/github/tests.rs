use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::TcpListener;
use std::path::Path;
use std::sync::{Arc, Mutex};

use serde_json::Value;

use super::{Annotation, Check, Repo, publish, repo_path};
use crate::diagnostic::{Diagnostic, Severity};

#[derive(Debug, Clone)]
struct Request {
    line: String,
    authorization: String,
    body: Value,
}

fn serve(replies: Vec<(u16, &'static str)>) -> (String, Arc<Mutex<Vec<Request>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let api = format!("http://{}", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&seen);
    drop(std::thread::spawn(move || {
        for (status, body) in replies {
            let Ok((stream, _)) = listener.accept() else {
                return;
            };
            let mut reader = BufReader::new(stream);
            let mut line = String::new();
            _ = reader.read_line(&mut line).unwrap();
            let mut length = 0;
            let mut authorization = String::new();
            loop {
                let mut header = String::new();
                _ = reader.read_line(&mut header).unwrap();
                let header = header.trim_end();
                if header.is_empty() {
                    break;
                }
                let (name, value) = header.split_once(':').unwrap();
                match name.to_ascii_lowercase().as_str() {
                    "content-length" => length = value.trim().parse().unwrap(),
                    "authorization" => value.trim().clone_into(&mut authorization),
                    _ => {}
                }
            }
            let mut payload = vec![0; length];
            reader.read_exact(&mut payload).unwrap();
            log.lock().unwrap().push(Request {
                line: line.trim_end().to_owned(),
                authorization,
                body: serde_json::from_slice(&payload).unwrap_or(Value::Null),
            });
            let reply = format!(
                "HTTP/1.1 {status} X\r\nconnection: close\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n{body}",
                body.len()
            );
            reader.into_inner().write_all(reply.as_bytes()).unwrap();
        }
    }));
    (api, seen)
}

fn repo(api: String) -> Repo {
    Repo {
        api,
        token: "secret".to_owned(),
        repository: "owner/project".to_owned(),
        head_sha: "abc123".to_owned(),
        workspace: None,
    }
}

fn diagnostic(line: usize, end_line: usize, severity: Severity) -> Diagnostic {
    Diagnostic {
        rule: "no-debugger".to_owned(),
        severity,
        path: "src/app.ts".to_owned(),
        line,
        column: 3,
        end_line,
        end_column: 11,
        message: "Unexpected debugger statement".to_owned(),
        source: None,
        fixable: false,
    }
}

fn annotations(count: usize) -> Vec<Annotation> {
    (1..=count)
        .filter_map(|line| {
            Annotation::new(
                "src/app.ts".to_owned(),
                &diagnostic(line, line, Severity::Warn),
            )
        })
        .collect()
}

const CREATED: &str = r#"{"id": 7, "html_url": "https://github.com/owner/project/runs/7"}"#;

#[test]
fn sends_annotations_in_batches_of_fifty() {
    let (api, seen) = serve(vec![(201, CREATED), (200, "{}"), (200, "{}")]);
    let check = Check {
        name: "rasp lint",
        failed: false,
        title: "0 errors, 120 warnings".to_owned(),
        summary: "### rasp",
        annotations: annotations(120),
    };
    let url = publish(&repo(api), &check).unwrap();
    assert_eq!(
        url, "https://github.com/owner/project/runs/7",
        "returns the run's page"
    );
    let seen = seen.lock().unwrap().clone();
    let lines: Vec<&str> = seen.iter().map(|r| r.line.as_str()).collect();
    assert_eq!(
        lines,
        [
            "POST /repos/owner/project/check-runs HTTP/1.1",
            "PATCH /repos/owner/project/check-runs/7 HTTP/1.1",
            "PATCH /repos/owner/project/check-runs/7 HTTP/1.1",
        ],
        "creates the run, then appends the rest"
    );
    let sizes: Vec<usize> = seen
        .iter()
        .map(|r| r.body["output"]["annotations"].as_array().unwrap().len())
        .collect();
    assert_eq!(sizes, [50, 50, 20], "at most 50 annotations per request");
    let created = &seen[0].body;
    assert_eq!(created["name"], "rasp lint", "names the run");
    assert_eq!(created["head_sha"], "abc123", "attaches it to the head");
    assert_eq!(created["conclusion"], "success", "warnings do not fail");
    assert_eq!(
        seen[0].authorization, "Bearer secret",
        "sends the token as a bearer token"
    );
    assert!(
        seen.iter()
            .all(|r| r.body["output"]["title"] == "0 errors, 120 warnings"),
        "every update repeats the title"
    );
}

#[test]
fn failed_runs_conclude_with_failure() {
    let (api, seen) = serve(vec![(201, CREATED)]);
    let check = Check {
        name: "rasp",
        failed: true,
        title: "1 error, 0 warnings".to_owned(),
        summary: "",
        annotations: annotations(1),
    };
    drop(publish(&repo(api), &check).unwrap());
    let seen = seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 1, "one request for one batch");
    assert_eq!(seen[0].body["conclusion"], "failure", "errors fail the run");
}

#[test]
fn caps_the_annotations_and_says_so() {
    let replies = std::iter::once((201, CREATED))
        .chain(std::iter::repeat_n((200, "{}"), 19))
        .collect();
    let (api, seen) = serve(replies);
    let check = Check {
        name: "rasp",
        failed: false,
        title: String::new(),
        summary: "### rasp",
        annotations: annotations(1030),
    };
    drop(publish(&repo(api), &check).unwrap());
    let seen = seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 20, "1000 annotations take 20 requests");
    assert!(
        seen[0].body["output"]["summary"]
            .as_str()
            .unwrap()
            .contains("first 1000 of 1030 findings"),
        "the summary names the cap"
    );
}

#[test]
fn reports_a_refused_token() {
    let (api, _) = serve(vec![(
        403,
        r#"{"message": "Resource not accessible by integration"}"#,
    )]);
    let check = Check {
        name: "rasp",
        failed: false,
        title: String::new(),
        summary: "",
        annotations: Vec::new(),
    };
    let error = publish(&repo(api), &check).unwrap_err();
    assert_eq!(format!("{error:#}"), "HTTP 403", "names the status");
}

#[test]
fn columns_only_for_single_line_findings() {
    let single = Annotation::new("a.ts".to_owned(), &diagnostic(4, 4, Severity::Error))
        .unwrap()
        .json();
    assert_eq!(single["start_column"], 3, "keeps the start column");
    assert_eq!(single["end_column"], 11, "keeps the end column");
    assert_eq!(single["annotation_level"], "failure", "errors are failures");
    let multi = Annotation::new("a.ts".to_owned(), &diagnostic(4, 6, Severity::Warn))
        .unwrap()
        .json();
    assert!(
        multi.get("start_column").is_none(),
        "GitHub rejects columns on multi-line annotations"
    );
    assert_eq!(multi["end_line"], 6, "keeps the end line");
    assert!(
        Annotation::new("a.ts".to_owned(), &diagnostic(1, 1, Severity::Off)).is_none(),
        "off findings are not annotated"
    );
}

#[test]
fn paths_are_relative_to_the_workspace() {
    let workspace = tempfile::tempdir().unwrap();
    let app = workspace.path().join("web");
    std::fs::create_dir_all(app.join("src")).unwrap();
    std::fs::write(app.join("src/main.ts"), "").unwrap();
    assert_eq!(
        repo_path(Some(workspace.path()), &app, "src/main.ts").as_deref(),
        Some("web/src/main.ts"),
        "prefixes the working directory"
    );
    assert_eq!(
        repo_path(Some(&app), workspace.path(), "elsewhere.ts"),
        None,
        "files outside the workspace are not annotated"
    );
    assert_eq!(
        repo_path(None, Path::new("."), "src/main.ts").as_deref(),
        Some("src/main.ts"),
        "without a workspace the path stays"
    );
}
