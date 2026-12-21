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
const TOKEN: &str = "s3cret-pack-token-0f9e";

#[derive(Clone)]
enum Route {
    Body(Vec<u8>),
    Private(Vec<u8>),
    Redirect(String),
}

#[derive(Debug, Clone)]
struct Hit {
    path: String,
    authorization: Option<String>,
}

type Routes = Arc<Mutex<BTreeMap<String, Route>>>;
type Hits = Arc<Mutex<Vec<Hit>>>;

struct Host {
    http: Arc<tiny_http::Server>,
    port: u16,
    routes: Routes,
    hits: Hits,
    thread: Option<JoinHandle<()>>,
}

impl Host {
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
                    let authorization = request
                        .headers()
                        .iter()
                        .find(|header| header.field.equiv("Authorization"))
                        .map(|header| header.value.as_str().to_owned());
                    hits.lock().unwrap().push(Hit {
                        path: path.clone(),
                        authorization: authorization.clone(),
                    });
                    let route = routes.lock().unwrap().get(&path).cloned();
                    let allowed = authorization.as_deref() == Some(&*format!("Bearer {TOKEN}"));
                    let response = match route {
                        Some(Route::Body(body)) => tiny_http::Response::from_data(body),
                        Some(Route::Private(body)) if allowed => {
                            tiny_http::Response::from_data(body)
                        }
                        Some(Route::Private(_)) => {
                            tiny_http::Response::from_data(Vec::new()).with_status_code(401)
                        }
                        Some(Route::Redirect(to)) => tiny_http::Response::from_data(Vec::new())
                            .with_status_code(302)
                            .with_header(
                                tiny_http::Header::from_bytes("Location", to.as_bytes()).unwrap(),
                            ),
                        None => tiny_http::Response::from_data(Vec::new()).with_status_code(404),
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

    fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{path}", self.port)
    }

    fn serve(&self, path: &str, body: impl Into<Vec<u8>>) {
        drop(
            self.routes
                .lock()
                .unwrap()
                .insert(path.to_owned(), Route::Body(body.into())),
        );
    }

    fn private(&self, path: &str, body: impl Into<Vec<u8>>) {
        drop(
            self.routes
                .lock()
                .unwrap()
                .insert(path.to_owned(), Route::Private(body.into())),
        );
    }

    fn redirect(&self, path: &str, to: String) {
        drop(
            self.routes
                .lock()
                .unwrap()
                .insert(path.to_owned(), Route::Redirect(to)),
        );
    }

    fn hits(&self) -> Vec<Hit> {
        self.hits.lock().unwrap().clone()
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        self.http.unblock();
        if let Some(thread) = self.thread.take() {
            thread.join().unwrap();
        }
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

fn index_pair() -> Ed25519KeyPair {
    Ed25519KeyPair::from_seed_unchecked(&[9; 32]).unwrap()
}

fn team_pair() -> Ed25519KeyPair {
    Ed25519KeyPair::from_seed_unchecked(&[7; 32]).unwrap()
}

fn public_pem(pair: &Ed25519KeyPair) -> String {
    let mut der = vec![
        0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x03, 0x21, 0x00,
    ];
    der.extend_from_slice(pair.public_key().as_ref());
    format!(
        "-----BEGIN PUBLIC KEY-----\n{}\n-----END PUBLIC KEY-----\n",
        STANDARD.encode(der)
    )
}

fn publish_index(host: &Host) {
    let mut pack: Value = serde_json::from_str(STRICT).unwrap();
    pack["minRasp"] = json!("0.1.0");
    let body = format!("{}\n", serde_json::to_string(&pack).unwrap()).into_bytes();
    let path = "packs/rasp/strict/1.1.0.json";
    let index = json!({
        "schemaVersion": 1,
        "serial": 1,
        "issued": "2026-12-01T00:00:00Z",
        "expires": "2099-01-01T00:00:00Z",
        "packs": { "rasp/strict": [{
            "version": "1.1.0",
            "minRasp": pack["minRasp"],
            "sha256": hex(&body),
            "size": body.len(),
            "path": path,
        }] },
    })
    .to_string();
    host.serve(&format!("/doctor/v1/{path}"), body);
    host.serve(
        "/doctor/v1/index.json",
        serde_json::to_vec(&json!({
            "keyId": "test",
            "algorithm": "ed25519",
            "signature": STANDARD.encode(index_pair().sign(index.as_bytes()).as_ref()),
            "index": index,
        }))
        .unwrap(),
    );
}

fn team_pack(version: &str, level: &str) -> String {
    format!(
        "{}\n",
        json!({
            "schemaVersion": 1,
            "name": "acme/team",
            "version": version,
            "minRasp": "0.1.0",
            "extends": ["rasp/strict@^1"],
            "custom": [{
                "id": "acme/no-legacy-api",
                "pattern": "legacyFetch\\(",
                "message": "Use the v2 API client",
                "level": level,
            }],
            "meta": { "acme/no-legacy-api": { "category": "architecture" } },
        })
    )
}

fn other_pack() -> String {
    format!(
        "{}\n",
        json!({
            "schemaVersion": 1,
            "name": "acme/other",
            "version": "1.0.0",
            "minRasp": "0.1.0",
            "custom": [{
                "id": "acme/no-todo-api",
                "pattern": "todoApi\\(",
                "message": "Remove the todo API",
                "level": "warn",
            }],
        })
    )
}

struct Project {
    _dir: tempfile::TempDir,
    root: PathBuf,
    home: PathBuf,
    index: String,
}

impl Project {
    fn new(index: &Host, packs: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("shop");
        let home = dir.path().join("home");
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("package.json"), "{ \"name\": \"shop\" }\n").unwrap();
        std::fs::write(
            root.join("src/api.js"),
            "export const load = () => legacyFetch(\"/cart\");\n",
        )
        .unwrap();
        let project = Self {
            _dir: dir,
            root,
            home,
            index: index.url("/doctor/v1/index.json"),
        };
        project.config(packs);
        project
    }

    fn config(&self, packs: &str) {
        std::fs::write(
            self.root.join("rasp.toml"),
            format!("[doctor]\npacks = [\n{packs}\n]\n"),
        )
        .unwrap();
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
                STANDARD.encode(index_pair().public_key().as_ref()),
            )
            .env("ACME_PACKS_TOKEN", TOKEN)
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

    fn cold_cache(&self) {
        drop(std::fs::remove_dir_all(&self.home));
    }

    fn cached(&self, sha: &str) -> PathBuf {
        self.home.join("packs/sha256").join(format!("{sha}.json"))
    }
}

fn text(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

fn ok_text(output: &Output) -> String {
    assert_eq!(output.status.code(), Some(0), "{}", text(output));
    text(output)
}

fn ok(output: &Output) {
    drop(ok_text(output));
}

fn failed_text(output: &Output, code: i32, needle: &str) -> String {
    let all = text(output);
    assert_eq!(output.status.code(), Some(code), "{all}");
    assert!(all.contains(needle), "expected {needle:?} in {all}");
    all
}

fn failed(output: &Output, code: i32, needle: &str) {
    drop(failed_text(output, code, needle));
}

fn files_under(dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(next) = stack.pop() {
        for entry in std::fs::read_dir(&next).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else {
                found.push(path);
            }
        }
    }
    found
}

fn quoted(url: &str) -> String {
    format!("  \"{url}\",")
}

fn findings(output: &Output) -> Vec<String> {
    let report: Value = serde_json::from_slice(&output.stdout)
        .unwrap_or_else(|error| panic!("{error}: {}", text(output)));
    report["findings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|finding| finding["rule"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn a_url_pack_is_locked_by_hash_and_runs_offline_from_the_cache() {
    let host = Host::start();
    publish_index(&host);
    let body = team_pack("1.0.0", "warn");
    host.serve("/team.json", body.clone());
    let url = host.url("/team.json");
    let project = Project::new(&host, &quoted(&url));

    ok(&project.run(&["update"]));
    let lock = project.lock();
    assert!(
        lock.contains(&format!(
            "spec = \"{url}\"\nname = \"acme/team\"\nversion = \"1.0.0\"\nurl = \"{url}\"\nsha256 = \"{}\"\nsigner = \"unsigned\"",
            hex(body.as_bytes())
        )),
        "{lock}"
    );
    let list = ok_text(&project.run(&["packs", "list"]));
    assert!(
        list.contains(&format!(
            "acme/team    1.0.0  {url}, unsigned, pinned by hash"
        )),
        "{list}"
    );

    let offline = project.offline(&["--locked", "--format", "json"]);
    assert!(
        findings(&offline).contains(&"acme/no-legacy-api".to_owned()),
        "{}",
        text(&offline)
    );

    project.cold_cache();
    failed(
        &project.offline(&["--locked"]),
        2,
        "it is not in the pack cache and RASP_OFFLINE is set",
    );
    let online = project.run(&["--locked", "--format", "json"]);
    assert!(findings(&online).contains(&"acme/no-legacy-api".to_owned()));
}

#[test]
fn the_token_goes_only_to_its_own_host_and_is_never_written_down() {
    let index = Host::start();
    publish_index(&index);
    let team = Host::start();
    let other = Host::start();
    team.serve("/team.json", team_pack("1.0.0", "warn"));
    other.serve("/other.json", other_pack());
    team.redirect("/moved.json", other.url("/other.json"));
    let project = Project::new(
        &index,
        &format!(
            "  {{ url = \"{}\", token-env = \"ACME_PACKS_TOKEN\" }},\n  {{ url = \"{}\", token-env = \"ACME_PACKS_TOKEN\" }},",
            team.url("/team.json"),
            team.url("/moved.json"),
        ),
    );

    let update = ok_text(&project.run(&["update"]));
    let bearer = format!("Bearer {TOKEN}");
    let team_hits = team.hits();
    assert!(
        team_hits
            .iter()
            .all(|hit| hit.authorization.as_deref() == Some(bearer.as_str())),
        "{team_hits:?}"
    );
    assert_eq!(team_hits.len(), 2, "{team_hits:?}");
    let other_hits = other.hits();
    assert_eq!(other_hits.len(), 1, "the redirect was followed");
    assert_eq!(other_hits[0].path, "/other.json");
    assert!(
        other_hits.iter().all(|hit| hit.authorization.is_none()),
        "{other_hits:?}"
    );
    assert!(index.hits().iter().all(|hit| hit.authorization.is_none()));

    let show = ok_text(&project.run(&["packs", "show", "acme/team"]));
    let report = ok_text(&project.run(&["--format", "json"]));
    let lock = project.lock();
    for written in [&update, &show, &report, &lock] {
        assert!(!written.contains(TOKEN), "{written}");
    }
    for file in files_under(&project.home) {
        let bytes = std::fs::read(&file).unwrap();
        assert!(
            !String::from_utf8_lossy(&bytes).contains(TOKEN),
            "{}",
            file.display()
        );
        assert!(!file.to_string_lossy().contains(TOKEN));
    }

    project.cold_cache();
    let missing = project
        .command(&["update"])
        .env_remove("ACME_PACKS_TOKEN")
        .output()
        .unwrap();
    let all = failed_text(
        &missing,
        2,
        "needs the token in ACME_PACKS_TOKEN, which is not set",
    );
    assert!(!all.contains(TOKEN));
    assert_eq!(all.matches("ACME_PACKS_TOKEN").count(), 1, "{all}");
}

#[test]
fn adding_a_url_pack_to_a_locked_project_shows_only_what_it_adds() {
    let host = Host::start();
    publish_index(&host);
    host.serve("/team.json", team_pack("1.0.0", "warn"));
    let url = host.url("/team.json");
    let project = Project::new(&host, "  \"rasp/strict@^1\",");
    ok(&project.run(&["update"]));
    project.config(&quoted(&url));
    let update = ok_text(&project.run(&["update"]));
    assert!(
        update.contains(
            "Packs:\n  + acme/team 1.0.0\nRules:\n  + acme/no-legacy-api warn\nScore 100 -> 98"
        ),
        "{update}"
    );

    project.config("  \"rasp/strict@^1\",");
    let removed = ok_text(&project.run(&["update"]));
    assert!(removed.contains("  - acme/team 1.0.0"), "{removed}");
    assert!(removed.contains("Score 98 -> 100"), "{removed}");
}

#[test]
fn a_changed_host_is_refused_until_update_shows_the_change() {
    let host = Host::start();
    publish_index(&host);
    host.serve("/team.json", team_pack("1.0.0", "warn"));
    let url = host.url("/team.json");
    let project = Project::new(&host, &quoted(&url));
    ok(&project.run(&["update"]));

    host.serve("/team.json", team_pack("1.0.0", "off"));
    let warm = project.run(&["--locked", "--format", "json"]);
    assert!(
        findings(&warm).contains(&"acme/no-legacy-api".to_owned()),
        "the locked bytes still apply"
    );
    let cold = project.home.with_file_name("cold-home");
    failed(
        &project
            .command(&["--locked"])
            .env("RASP_HOME", &cold)
            .output()
            .unwrap(),
        2,
        &format!(
            "cannot load pack {url}: its host now serves bytes whose sha256 differs from the lock, so rasp refuses them"
        ),
    );

    host.serve("/team.json", team_pack("1.1.0", "error"));
    let update = ok_text(&project.run(&["update"]));
    assert!(update.contains("acme/team 1.0.0 -> 1.1.0"), "{update}");
    assert!(
        update.contains("~ acme/no-legacy-api warn -> error"),
        "{update}"
    );
    assert!(update.contains("Score "), "{update}");
    ok(&project.run(&["packs", "verify"]));
}

#[test]
fn verify_reports_a_corrupted_cache_and_a_changed_local_pack() {
    let host = Host::start();
    publish_index(&host);
    let body = team_pack("1.0.0", "warn");
    host.serve("/team.json", body.clone());
    let project = Project::new(
        &host,
        &format!(
            "{}\n  \"./packs/local.json\",",
            quoted(&host.url("/team.json"))
        ),
    );
    std::fs::create_dir_all(project.root.join("packs")).unwrap();
    std::fs::write(project.root.join("packs/local.json"), other_pack()).unwrap();
    ok(&project.run(&["update"]));

    let clean = ok_text(&project.run(&["packs", "verify"]));
    assert!(
        clean.contains("ok    acme/team 1.0.0  pack cache"),
        "{clean}"
    );
    assert!(
        clean.contains("ok    acme/other 1.0.0  local file"),
        "{clean}"
    );
    let lock = project.lock();

    let cached = project.cached(&hex(body.as_bytes()));
    std::fs::write(&cached, team_pack("1.0.0", "off")).unwrap();
    std::fs::write(
        project.root.join("packs/local.json"),
        other_pack().replace("warn", "error"),
    )
    .unwrap();
    let broken = project.run(&["packs", "verify"]);
    let all = failed_text(&broken, 1, "FAIL  acme/team 1.0.0  the cached copy");
    assert!(all.contains("does not match the lock"), "{all}");
    assert!(
        all.contains("FAIL  acme/other 1.0.0  the file changed since the lock was written"),
        "{all}"
    );
    assert_eq!(project.lock(), lock, "verify never writes the lock");
    assert!(cached.is_file(), "verify never repairs the cache");

    std::fs::write(project.root.join("packs/local.json"), other_pack()).unwrap();
    drop(project.run(&["--format", "json"]));
    let healed = ok_text(&project.run(&["packs", "verify"]));
    assert!(
        healed.contains("ok    acme/team 1.0.0  pack cache"),
        "{healed}"
    );

    project.cold_cache();
    failed(
        &project.offline(&["packs", "verify"]),
        1,
        "not in the pack cache, and RASP_OFFLINE is set",
    );
    let fetched = ok_text(&project.run(&["packs", "verify"]));
    assert!(
        fetched.contains("ok    acme/team 1.0.0  downloaded"),
        "{fetched}"
    );
    assert!(
        fetched.contains("ok    rasp/strict 1.1.0  downloaded"),
        "{fetched}"
    );
}

#[test]
fn a_signed_pack_locks_its_key_and_refuses_a_bad_signature() {
    let host = Host::start();
    publish_index(&host);
    let body = team_pack("1.0.0", "warn");
    host.serve("/team.json", body.clone());
    host.serve(
        "/team.json.sig",
        STANDARD.encode(team_pair().sign(body.as_bytes()).as_ref()),
    );
    let url = host.url("/team.json");
    let project = Project::new(
        &host,
        &format!("  {{ url = \"{url}\", key = \"keys/acme.pem\" }},"),
    );
    std::fs::create_dir_all(project.root.join("keys")).unwrap();
    std::fs::write(project.root.join("keys/acme.pem"), public_pem(&team_pair())).unwrap();

    ok(&project.run(&["update"]));
    let lock = project.lock();
    let signer = lock
        .lines()
        .find_map(|line| line.strip_prefix("signer = \"ed25519:"))
        .unwrap_or_else(|| panic!("{lock}"));
    assert_eq!(signer.len(), 17, "{lock}");
    let list = ok_text(&project.run(&["packs", "list"]));
    assert!(
        list.contains(&format!("{url}, signed by ed25519:")),
        "{list}"
    );
    ok(&project.run(&["packs", "verify"]));

    project.config(&format!(
        "  {{ url = \"{url}\", key = \"\"\"{}\"\"\" }},",
        public_pem(&team_pair())
    ));
    ok(&project.run(&["--locked"]));

    project.config(&quoted(&url));
    failed(&project.run(&["--locked"]), 2, "is locked as ed25519:");

    project.config(&format!(
        "  {{ url = \"{url}\", key = \"keys/acme.pem\" }},"
    ));
    host.serve(
        "/team.json.sig",
        STANDARD.encode(team_pair().sign(b"something else").as_ref()),
    );
    project.cold_cache();
    failed(
        &project.run(&["update"]),
        2,
        "the signature does not match ed25519:",
    );
}

#[test]
fn urls_need_https_and_keep_secrets_out_of_errors() {
    let host = Host::start();
    publish_index(&host);
    let project = Project::new(&host, &quoted("http://packs.acme.dev/team.json"));
    failed(&project.run(&["update"]), 2, "packs from a URL need https");
    project.config(&quoted("https://ci:hunter2@packs.acme.dev/team.json"));
    let all = failed_text(&project.run(&[]), 2, "use token-env for private hosting");
    assert!(!all.contains("hunter2"), "{all}");

    let mut pack: Value = serde_json::from_str(&team_pack("1.0.0", "warn")).unwrap();
    pack["extends"] = json!([host.url("/base.json")]);
    host.serve("/team.json", pack.to_string());
    project.config(&quoted(&host.url("/team.json")));
    failed(&project.run(&["update"]), 2, "is not a valid doctor pack");
}

#[test]
fn show_describes_a_url_pack_and_a_built_in_pack() {
    let host = Host::start();
    publish_index(&host);
    host.serve("/team.json", team_pack("1.0.0", "warn"));
    let url = host.url("/team.json");
    let project = Project::new(&host, &quoted(&url));
    failed(
        &project.run(&["packs", "verify"]),
        2,
        "there is no .rasp/doctor.lock, so there is nothing to verify",
    );
    ok(&project.run(&["update"]));

    let show = ok_text(&project.run(&["packs", "show", "acme/team"]));
    assert!(show.starts_with("acme/team 1.0.0\n"), "{show}");
    assert!(
        show.contains(&format!("source   {url}, unsigned, pinned by hash")),
        "{show}"
    );
    assert!(show.contains("extends  rasp/strict@^1"), "{show}");
    assert!(show.contains("applies  always"), "{show}");
    assert!(
        show.contains("acme/no-legacy-api  warn   Architecture: Use the v2 API client"),
        "{show}"
    );

    let json: Value = serde_json::from_slice(
        &project
            .run(&["packs", "show", &url, "--format", "json"])
            .stdout,
    )
    .unwrap();
    assert_eq!(json["name"], "acme/team");
    assert_eq!(json["rules"][0]["rule"], "acme/no-legacy-api");

    let strict = ok_text(&project.run(&["packs", "show", "rasp/strict"]));
    assert!(strict.contains("Rules ("), "{strict}");
    assert!(strict.contains("eslint/no-debugger"), "{strict}");
    failed(
        &project.run(&["packs", "show", "acme/nothing"]),
        2,
        "this project uses no pack acme/nothing",
    );
}

fn publish_signed(host: &Host, body: &str) {
    host.private("/team.json", body.to_owned());
    host.private(
        "/team.json.sig",
        STANDARD.encode(team_pair().sign(body.as_bytes()).as_ref()),
    );
}

#[test]
fn a_team_shares_a_signed_pack_from_a_private_host_and_ci_holds_it_to_the_lock() {
    let host = Host::start();
    publish_index(&host);
    let url = host.url("/team.json");
    publish_signed(&host, &team_pack("1.0.0", "warn"));
    let shop = Project::new(&host, "  \"rasp/strict@^1\",");
    std::fs::create_dir_all(shop.root.join("keys")).unwrap();
    std::fs::write(shop.root.join("keys/acme.pem"), public_pem(&team_pair())).unwrap();
    ok(&shop.run(&["update"]));
    let ci = |project: &Project, args: &[&str]| {
        project
            .command(args)
            .env("CI", "true")
            .env_remove("ACME_PACKS_TOKEN")
            .output()
            .unwrap()
    };

    shop.config(&format!(
        "  {{ url = \"{url}\", token-env = \"ACME_PACKS_TOKEN\", key = \"keys/acme.pem\" }},"
    ));
    failed(
        &ci(&shop, &[]),
        2,
        &format!("pack {url} is not in .rasp/doctor.lock"),
    );
    let without = shop
        .command(&["update"])
        .env_remove("ACME_PACKS_TOKEN")
        .output()
        .unwrap();
    failed(
        &without,
        2,
        "needs the token in ACME_PACKS_TOKEN, which is not set",
    );
    let wrong = shop
        .command(&["update"])
        .env("ACME_PACKS_TOKEN", "not-the-token")
        .output()
        .unwrap();
    failed(&wrong, 2, "401");
    let added = ok_text(&shop.run(&["update"]));
    assert!(
        added.contains(
            "Packs:\n  + acme/team 1.0.0\nRules:\n  + acme/no-legacy-api warn\nScore 100 -> 98"
        ),
        "{added}"
    );
    let list = ok_text(&shop.run(&["packs", "list"]));
    assert!(list.contains(", signed by ed25519:"), "{list}");
    assert!(list.contains(", pinned by hash"), "{list}");

    let first = ci(&shop, &["--format", "json"]);
    assert_eq!(first.status.code(), Some(0), "{}", text(&first));
    assert_eq!(findings(&first), vec!["acme/no-legacy-api".to_owned()]);
    ok(&ci(&shop, &["packs", "verify"]));

    publish_signed(&host, &team_pack("1.1.0", "error"));
    let pinned = ci(&shop, &["--format", "json"]);
    assert_eq!(pinned.status.code(), Some(0), "the lock still holds 1.0.0");
    let moved = ok_text(&shop.run(&["update"]));
    assert!(moved.contains("  acme/team 1.0.0 -> 1.1.0"), "{moved}");
    assert!(
        moved.contains("  ~ acme/no-legacy-api warn -> error"),
        "{moved}"
    );
    failed(&ci(&shop, &[]), 1, "gate failed");

    let lock = shop.lock();
    host.private("/team.json", team_pack("1.2.0", "off"));
    failed(
        &shop.run(&["update"]),
        2,
        "the signature does not match ed25519:",
    );
    assert_eq!(shop.lock(), lock, "a refused update leaves the lock alone");

    let sha = lock
        .lines()
        .skip_while(|line| !line.contains("team.json"))
        .find_map(|line| line.strip_prefix("sha256 = \""))
        .unwrap()
        .trim_end_matches('"')
        .to_owned();
    std::fs::write(shop.cached(&sha), team_pack("1.1.0", "off")).unwrap();
    failed(
        &ci(&shop, &["packs", "verify"]),
        1,
        "FAIL  acme/team 1.1.0  the cached copy",
    );
    publish_signed(&host, &team_pack("1.1.0", "error"));
    failed(
        &shop.run(&["--locked", "--fail-on", "error"]),
        1,
        "gate failed",
    );
    ok(&ci(&shop, &["packs", "verify"]));

    shop.cold_cache();
    failed(
        &shop.offline(&["--locked"]),
        2,
        "it is not in the pack cache and RASP_OFFLINE is set",
    );
}
