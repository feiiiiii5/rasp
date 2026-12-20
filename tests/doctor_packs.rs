use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use ring::signature::{Ed25519KeyPair, KeyPair as _};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};

const STRICT: &str = include_str!("../data/doctor/packs/rasp/strict/1.1.0.json");

type Routes = Arc<Mutex<BTreeMap<String, Vec<u8>>>>;
type Hits = Arc<Mutex<Vec<String>>>;

struct Server {
    http: Arc<tiny_http::Server>,
    port: u16,
    routes: Routes,
    hits: Hits,
    thread: Option<JoinHandle<()>>,
}

impl Server {
    fn start() -> Self {
        let http = Arc::new(tiny_http::Server::http("127.0.0.1:0").unwrap());
        let port = http.server_addr().to_ip().unwrap().port();
        let routes: Routes = Arc::default();
        let hits: Hits = Arc::default();
        let thread = {
            let (server, routes, hits) =
                (Arc::clone(&http), Arc::clone(&routes), Arc::clone(&hits));
            std::thread::spawn(move || {
                for request in server.incoming_requests() {
                    let path = request.url().to_owned();
                    hits.lock().unwrap().push(path.clone());
                    let body = routes.lock().unwrap().get(&path).cloned();
                    let tag = body.as_ref().map(|body| format!("\"{}\"", hex(body)));
                    let matches = request.headers().iter().any(|header| {
                        header.field.equiv("If-None-Match")
                            && Some(header.value.as_str()) == tag.as_deref()
                    });
                    let response = match (body, tag) {
                        (Some(_), Some(_)) if matches => {
                            tiny_http::Response::from_data(Vec::new()).with_status_code(304)
                        }
                        (Some(body), Some(tag)) => tiny_http::Response::from_data(body)
                            .with_header(
                                tiny_http::Header::from_bytes("ETag", tag.as_bytes()).unwrap(),
                            ),
                        _ => tiny_http::Response::from_data(Vec::new()).with_status_code(404),
                    };
                    drop(request.respond(response));
                }
            })
        };
        Self {
            http,
            port,
            routes,
            hits,
            thread: Some(thread),
        }
    }

    fn url(&self) -> String {
        format!("http://127.0.0.1:{}/doctor/v1/index.json", self.port)
    }

    fn serve(&self, path: &str, body: Vec<u8>) {
        drop(self.routes.lock().unwrap().insert(path.to_owned(), body));
    }

    fn hits(&self) -> Vec<String> {
        self.hits.lock().unwrap().clone()
    }

    fn stop(&mut self) {
        self.http.unblock();
        if let Some(thread) = self.thread.take() {
            thread.join().unwrap();
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop();
    }
}

fn hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .fold(String::new(), |mut out, byte| {
            _ = write!(out, "{byte:02x}");
            out
        })
}

fn pair() -> Ed25519KeyPair {
    Ed25519KeyPair::from_seed_unchecked(&[9; 32]).unwrap()
}

fn strict(version: &str, min_rasp: &str) -> Vec<u8> {
    let mut pack: Value = serde_json::from_str(STRICT).unwrap();
    pack["version"] = json!(version);
    pack["minRasp"] = json!(min_rasp);
    format!("{}\n", serde_json::to_string(&pack).unwrap()).into_bytes()
}

struct Release {
    version: &'static str,
    min_rasp: &'static str,
}

const fn release(version: &'static str, min_rasp: &'static str) -> Release {
    Release { version, min_rasp }
}

fn publish(server: &Server, serial: u64, expires: &str, releases: &[Release]) {
    let mut entries = Vec::new();
    for release in releases {
        let body = strict(release.version, release.min_rasp);
        let path = format!("packs/rasp/strict/{}.json", release.version);
        entries.push(json!({
            "version": release.version,
            "minRasp": release.min_rasp,
            "sha256": hex(&body),
            "size": body.len(),
            "path": path,
        }));
        server.serve(&format!("/doctor/v1/{path}"), body);
    }
    let index = json!({
        "schemaVersion": 1,
        "serial": serial,
        "issued": "2026-12-01T00:00:00Z",
        "expires": expires,
        "packs": { "rasp/strict": entries },
    })
    .to_string();
    let envelope = json!({
        "keyId": "test",
        "algorithm": "ed25519",
        "signature": STANDARD.encode(pair().sign(index.as_bytes()).as_ref()),
        "index": index,
    });
    server.serve(
        "/doctor/v1/index.json",
        serde_json::to_vec_pretty(&envelope).unwrap(),
    );
}

const FUTURE: &str = "2099-01-01T00:00:00Z";
const PAST: &str = "2020-01-01T00:00:00Z";

struct Project {
    _dir: tempfile::TempDir,
    root: PathBuf,
    home: PathBuf,
    index: String,
}

impl Project {
    fn new(index: String) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("shop");
        let home = dir.path().join("home");
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("package.json"), r#"{ "name": "shop" }"#).unwrap();
        std::fs::write(
            root.join("rasp.toml"),
            "[doctor]\npacks = [\"rasp/strict@^1\"]\n",
        )
        .unwrap();
        std::fs::write(
            root.join("src/cart.js"),
            "export function total(items) {\n  return items.reduce((sum, item) => sum + item.price, 0);\n}\n",
        )
        .unwrap();
        Self {
            _dir: dir,
            root,
            home,
            index,
        }
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_rasp"));
        _ = command
            .arg("doctor")
            .args(args)
            .current_dir(&self.root)
            .env("NO_COLOR", "1")
            .env("RASP_HOME", &self.home)
            .env("RASP_DOCTOR_INDEX_URL", &self.index)
            .env(
                "RASP_DOCTOR_TEST_KEY",
                STANDARD.encode(pair().public_key().as_ref()),
            )
            .env_remove("RASP_OFFLINE")
            .env_remove("CI")
            .env_remove("GITHUB_ACTIONS");
        command
    }

    fn run(&self, args: &[&str]) -> Output {
        self.command(args).output().unwrap()
    }

    fn offline(&self, args: &[&str]) -> Output {
        self.command(args)
            .env("RASP_OFFLINE", "1")
            .output()
            .unwrap()
    }

    fn lock(&self) -> String {
        std::fs::read_to_string(self.root.join(".rasp/doctor.lock")).unwrap_or_default()
    }

    fn cache(&self) -> PathBuf {
        self.home.join("packs")
    }
}

fn text(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

fn ok(output: &Output) -> String {
    assert_eq!(output.status.code(), Some(0), "{}", text(output));
    text(output)
}

fn failed(output: &Output, code: i32, needle: &str) {
    let all = text(output);
    assert_eq!(output.status.code(), Some(code), "{all}");
    assert!(all.contains(needle), "expected {needle:?} in {all}");
}

fn strict_in_report(output: &Output) -> (String, String) {
    let report: Value = serde_json::from_slice(&output.stdout)
        .unwrap_or_else(|error| panic!("{error}: {}", text(output)));
    let pack = report["packs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|pack| pack["name"] == "rasp/strict")
        .unwrap();
    (
        pack["version"].as_str().unwrap().to_owned(),
        pack["source"].as_str().unwrap().to_owned(),
    )
}

fn locked_strict(project: &Project, args: &[&str]) -> (String, String) {
    let mut all = vec!["--locked", "--format", "json"];
    all.extend_from_slice(args);
    let output = project.run(&all);
    strict_in_report(&output)
}

fn path(project: &Project, sha: &str) -> PathBuf {
    project.cache().join("sha256").join(format!("{sha}.json"))
}

fn exists(path: &Path) -> bool {
    path.is_file()
}

#[test]
fn update_locks_the_newest_readable_version_and_a_locked_run_uses_its_bytes() {
    let server = Server::start();
    let project = Project::new(server.url());
    publish(
        &server,
        1,
        FUTURE,
        &[
            release("1.1.0", "0.1.0"),
            release("1.2.0", "0.1.0"),
            release("9.0.0", "99.0.0"),
        ],
    );
    let out = ok(&project.run(&["update"]));
    assert!(out.contains("rasp/strict 1.1.0 -> 1.2.0"), "{out}");
    assert!(out.contains("Score "), "{out}");
    let lock = project.lock();
    assert!(lock.starts_with("version = 1\n"), "{lock}");
    assert!(lock.contains("spec = \"rasp/strict@^1\""), "{lock}");
    assert!(lock.contains("version = \"1.2.0\""), "{lock}");
    assert!(lock.contains("signer = \"test\""), "{lock}");
    let sha = hex(&strict("1.2.0", "0.1.0"));
    assert!(lock.contains(&sha), "{lock}");
    assert!(exists(&path(&project, &sha)));

    let before = server.hits().len();
    assert_eq!(
        locked_strict(&project, &[]),
        ("1.2.0".to_owned(), "locked".to_owned())
    );
    assert_eq!(
        server.hits().len(),
        before,
        "a locked run never reads the index"
    );

    std::fs::remove_dir_all(project.cache()).unwrap();
    assert_eq!(locked_strict(&project, &[]).0, "1.2.0");
    assert!(
        exists(&path(&project, &sha)),
        "a wiped cache is filled again"
    );
    assert_eq!(
        server.hits().last().map(String::as_str),
        Some("/doctor/v1/packs/rasp/strict/1.2.0.json")
    );

    let listed = ok(&project.run(&["packs", "list"]));
    assert!(
        listed.contains("rasp/strict  1.2.0  locked, signed by test"),
        "{listed}"
    );

    let again = ok(&project.run(&["update"]));
    assert!(again.contains("up to date"), "{again}");
    drop(ok(&project.run(&["update", "--check"])));
}

#[test]
fn offline_runs_keep_the_locked_packs_and_name_a_missing_one() {
    let server = Server::start();
    let project = Project::new(server.url());
    publish(&server, 1, FUTURE, &[release("1.2.0", "0.1.0")]);
    drop(ok(&project.run(&["update"])));
    let output = project
        .command(&["--locked", "--format", "json"])
        .env("RASP_OFFLINE", "1")
        .output()
        .unwrap();
    assert_eq!(strict_in_report(&output).0, "1.2.0");
    std::fs::remove_dir_all(project.cache()).unwrap();
    failed(
        &project.offline(&["--locked"]),
        2,
        "cannot load rasp/strict 1.2.0 from .rasp/doctor.lock; run rasp doctor update while online",
    );
}

#[test]
fn a_locked_built_in_version_needs_no_cache_and_no_network() {
    let project = Project::new("http://127.0.0.1:9/doctor/v1/index.json".to_owned());
    let pinned: Value =
        serde_json::from_str(include_str!("fixtures/doctor/published.json")).unwrap();
    let sha = pinned["rasp/strict@1.1.0"]["sha256"].as_str().unwrap();
    std::fs::create_dir_all(project.root.join(".rasp")).unwrap();
    std::fs::write(
        project.root.join(".rasp/doctor.lock"),
        format!(
            "version = 1\n\n[[pack]]\nspec = \"rasp/strict@^1\"\nname = \"rasp/strict\"\nversion = \"1.1.0\"\nurl = \"https://rasp.pulkit.page/doctor/v1/packs/rasp/strict/1.1.0.json\"\nsha256 = \"{sha}\"\nsigner = \"rasp-2026\"\n"
        ),
    )
    .unwrap();
    let output = project
        .command(&["--locked", "--format", "json"])
        .env("RASP_OFFLINE", "1")
        .output()
        .unwrap();
    assert_eq!(
        strict_in_report(&output),
        ("1.1.0".to_owned(), "locked".to_owned())
    );
    assert!(!project.cache().exists());
}

#[test]
fn an_expired_index_keeps_the_locked_packs_and_update_will_not_move_them() {
    let server = Server::start();
    let project = Project::new(server.url());
    publish(&server, 1, FUTURE, &[release("1.2.0", "0.1.0")]);
    drop(ok(&project.run(&["update"])));
    let lock = project.lock();
    publish(
        &server,
        2,
        PAST,
        &[release("1.2.0", "0.1.0"), release("1.3.0", "0.1.0")],
    );
    let output = project.run(&["update"]);
    failed(&output, 2, "will not move .rasp/doctor.lock");
    assert!(text(&output).contains("expired"), "{}", text(&output));
    assert_eq!(project.lock(), lock);
    assert_eq!(locked_strict(&project, &[]).0, "1.2.0");
}

#[test]
fn a_server_that_is_down_is_like_being_offline() {
    let mut server = Server::start();
    let project = Project::new(server.url());
    publish(&server, 1, FUTURE, &[release("1.2.0", "0.1.0")]);
    drop(ok(&project.run(&["update"])));
    let lock = project.lock();
    server.stop();
    failed(&project.run(&["update"]), 2, "cannot fetch the pack index");
    assert_eq!(project.lock(), lock);
    assert_eq!(locked_strict(&project, &[]).0, "1.2.0");
}

#[test]
fn a_replayed_older_index_is_refused() {
    let server = Server::start();
    let project = Project::new(server.url());
    publish(&server, 5, FUTURE, &[release("1.2.0", "0.1.0")]);
    drop(ok(&project.run(&["update"])));
    let lock = project.lock();
    publish(&server, 4, FUTURE, &[release("1.3.0", "0.1.0")]);
    failed(&project.run(&["update"]), 2, "older than the 5");
    assert_eq!(project.lock(), lock);
}

#[test]
fn a_tampered_pack_body_is_refused() {
    let server = Server::start();
    let project = Project::new(server.url());
    publish(&server, 1, FUTURE, &[release("1.2.0", "0.1.0")]);
    server.serve(
        "/doctor/v1/packs/rasp/strict/1.2.0.json",
        strict("1.2.0", "0.1.1"),
    );
    failed(&project.run(&["update"]), 2, "does not match the sha256");
    assert_eq!(project.lock(), "");
}

#[test]
fn update_check_reports_without_writing() {
    let server = Server::start();
    let project = Project::new(server.url());
    publish(&server, 1, FUTURE, &[release("1.1.0", "0.1.0")]);
    let output = project.run(&["update", "--check"]);
    failed(&output, 1, "would change .rasp/doctor.lock");
    assert_eq!(project.lock(), "");
    drop(ok(&project.run(&["update"])));
    drop(ok(&project.run(&["update", "--check"])));
    publish(
        &server,
        2,
        FUTURE,
        &[release("1.1.0", "0.1.0"), release("1.2.0", "0.1.0")],
    );
    let lock = project.lock();
    let output = project.run(&["update", "--check"]);
    failed(&output, 1, "rasp/strict 1.1.0 -> 1.2.0");
    assert_eq!(project.lock(), lock);
}

#[test]
fn ci_needs_a_lock_that_covers_every_pack() {
    let server = Server::start();
    let project = Project::new(server.url());
    let output = project.command(&[]).env("CI", "1").output().unwrap();
    failed(&output, 2, "needs .rasp/doctor.lock in CI");
    failed(&project.run(&["--locked"]), 2, "run rasp doctor update");
    publish(&server, 1, FUTURE, &[release("1.1.0", "0.1.0")]);
    drop(ok(&project.run(&["update"])));
    let output = project
        .command(&["--format", "json", "--fail-on", "none"])
        .env("CI", "1")
        .output()
        .unwrap();
    assert_eq!(strict_in_report(&output).1, "locked");
    failed(
        &project.run(&["--locked", "--pack", "rasp/react@^1"]),
        2,
        "pack rasp/react@^1 is not in .rasp/doctor.lock",
    );
}

#[test]
fn without_a_lock_a_plain_run_uses_the_built_in_packs_offline() {
    let project = Project::new("http://127.0.0.1:9/doctor/v1/index.json".to_owned());
    let output = project
        .command(&["--format", "json"])
        .env("RASP_OFFLINE", "1")
        .output()
        .unwrap();
    assert_eq!(
        strict_in_report(&output),
        ("1.1.0".to_owned(), "built-in".to_owned())
    );
    let listed = ok(&project.run(&["packs", "list"]));
    assert!(listed.contains("built into rasp"), "{listed}");
    assert!(listed.contains("No .rasp/doctor.lock yet"), "{listed}");
}
