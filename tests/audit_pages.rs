#![cfg(unix)]

use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::process::{Command, Output};
use std::sync::{Arc, Mutex};

use serde_json::Value;

const FAKE: &str = r#"#!/bin/sh
. "$0.env"
[ "$1" = stand-in-for-chrome ] && { sleep 30; exit; }
while IFS= read -r line; do
url=$(printf '%s' "$line" | sed 's/.*"url":"\([^"]*\)".*/\1/')
ff=mobile
case "$line" in *'"desktop":true'*) ff=desktop ;; esac
headers=$(printf '%s' "$line" | sed -n 's/.*"headers":\({[^}]*}\).*/\1/p')
path="/${url#http://*/}"
echo "$path $ff $headers" >> "$FAKE_LOG"
env > "$FAKE_LOG.env"
tries=$(grep -c "^$path $ff" "$FAKE_LOG")
case "$path" in
  *crash-once*) [ "$tries" = 1 ] && { echo "Chrome went away $headers" >&2; exit 1; } ;;
  *rebuilt*) [ "$tries" = 1 ] && echo '<p>new</p>' >> "$(dirname "$FAKE_LOG")/dist${path}index.html" ;;
  *crash*) echo "Chrome went away $headers" >&2; exit 1 ;;
  *hang*) "$0" stand-in-for-chrome ;;
  *gone*) echo '{"report":{"runtimeError":{"code":"ERRORED_DOCUMENT_REQUEST","message":"Unable to load the page (Status code: 404)"}}}'; continue ;;
esac
final="$url"
case "$path" in
  *leaves*) final=https://elsewhere.test/ ;;
  *login*) final="${url%"$path"}/signin/" ;;
esac
score=0.95
case "$path" in *slow*) score="${FAKE_SLOW:-0.6}" ;; esac
alt=1
case "$path" in *blog*) alt=0 ;; esac
warning=$(printf '%s' "$headers" | tr -d '"{}')
extra=
[ -n "$FAKE_CDN" ] && extra=",{\"url\":\"$FAKE_CDN\",\"resourceType\":\"Script\",\"transferSize\":5}"
tr -d '\n' <<JSON
{"report":{"lighthouseVersion":"13.9.0","requestedUrl":"$url","finalDisplayedUrl":"$final","runWarnings":["seen $warning"],
"categories":{"performance":{"score":$score,"auditRefs":[]},
"accessibility":{"score":0.9,"auditRefs":[{"id":"image-alt","weight":10},{"id":"other","weight":10}]},
"best-practices":{"score":1,"auditRefs":[]},"seo":{"score":1,"auditRefs":[]}},
"audits":{"image-alt":{"id":"image-alt","title":"Image elements do not have [alt] attributes","description":"Describe images. [Learn more](https://example.test/alt).","score":$alt,"scoreDisplayMode":"binary",
"details":{"type":"table","items":[{"node":{"type":"node","selector":"body > img","snippet":"<img src=\"/logo.png\" class=\"site-logo\">"}}]}},
"other":{"id":"other","title":"Other","description":"","score":1},
"largest-contentful-paint":{"numericValue":1200},
"network-requests":{"details":{"items":[{"url":"$url","resourceType":"Document","transferSize":2048},{"url":"${url%"$path"}/logo.png","resourceType":"Image","transferSize":10}$extra]}}}}}
JSON
echo
done
"#;

struct Site {
    dir: tempfile::TempDir,
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

impl Site {
    fn new(config: &str, pages: &[&str]) -> Self {
        let site = Self {
            dir: tempfile::tempdir_in("/tmp").unwrap(),
        };
        std::fs::create_dir_all(site.root().join(".git")).unwrap();
        site.write("rasp.toml", config);
        site.write("dist/logo.png", "png");
        site.write("fake-chrome", "");
        site.write("fake", FAKE);
        std::fs::set_permissions(
            site.root().join("fake"),
            std::fs::Permissions::from_mode(0o755),
        )
        .unwrap();
        site.tell(&[]);
        for page in pages {
            site.page(page, "");
        }
        site
    }

    fn root(&self) -> &Path {
        self.dir.path()
    }

    fn write(&self, path: &str, content: &str) {
        let full = self.root().join(path);
        std::fs::create_dir_all(full.parent().unwrap()).unwrap();
        std::fs::write(full, content).unwrap();
    }

    fn page(&self, path: &str, body: &str) {
        self.write(
            &format!("dist{path}index.html"),
            &format!(
                "<!doctype html>\n<html lang=\"en\">\n<head>\n<meta name=\"viewport\" content=\"width=device-width\">\n<title>x</title>\n</head>\n<body>\n<img src=\"/logo.png\" class=\"site-logo\">{body}\n</body>\n</html>\n"
            ),
        );
    }

    fn tell(&self, values: &[(&str, &str)]) {
        let log = self.root().join("log").display().to_string();
        let lines: Vec<String> = std::iter::once(&("FAKE_LOG", log.as_str()))
            .chain(values)
            .filter(|(name, _)| name.starts_with("FAKE_"))
            .map(|(name, value)| format!("{name}='{value}'\n"))
            .collect();
        self.write("fake.env", &lines.concat());
    }

    fn run_with(&self, args: &[&str], env: &[(&str, &str)]) -> Output {
        self.tell(env);
        let mut command = Command::new(env!("CARGO_BIN_EXE_rasp"));
        for name in [
            "GITHUB_ACTIONS",
            "GITHUB_STEP_SUMMARY",
            "GITHUB_TOKEN",
            "RASP_GITHUB_TOKEN",
            "GITHUB_EVENT_PATH",
            "RASP_CACHE_DIR",
        ] {
            _ = command.env_remove(name);
        }
        command
            .args(args)
            .current_dir(self.root())
            .env("NO_COLOR", "1")
            .env("RASP_LIGHTHOUSE", self.root().join("fake"))
            .envs(env.iter().copied())
            .output()
            .unwrap()
    }

    fn audit(&self, args: &[&str]) -> Output {
        let mut all = vec!["audit", "web", "--chrome", "fake-chrome", "--no-static"];
        all.extend_from_slice(args);
        self.run_with(&all, &[])
    }

    fn report(&self, args: &[&str]) -> (Option<i32>, Value) {
        let mut all = vec!["--output-format", "json"];
        all.extend_from_slice(args);
        let output = self.audit(&all);
        let report = serde_json::from_slice(&output.stdout)
            .unwrap_or_else(|error| panic!("{error}: {}", text(&output.stderr)));
        (output.status.code(), report)
    }

    fn log(&self) -> Vec<String> {
        std::fs::read_to_string(self.root().join("log"))
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }
}

fn targets(report: &Value) -> Vec<&str> {
    let mut all: Vec<&str> = report["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|result| result["target"].as_str().unwrap())
        .collect();
    all.sort_unstable();
    all
}

const ONE: &str = "[audit.web]\ndir = \"dist\"\nruns = 1\nform-factors = [\"mobile\"]\n";

#[test]
fn a_folder_is_audited_whole_and_one_template_mistake_is_one_line() {
    let pages: Vec<String> = (0..30).map(|n| format!("/blog/post-{n}/")).collect();
    let pages: Vec<&str> = pages.iter().map(String::as_str).chain(["/"]).collect();
    let site = Site::new(ONE, &pages);
    site.write(
        "src/Logo.astro",
        "---\n---\n<img src=\"/logo.png\" class=\"site-logo\">\n",
    );
    let (code, report) = site.report(&["--jobs", "4"]);
    assert_eq!(code, Some(0), "{report}");
    assert_eq!(report["results"].as_array().unwrap().len(), 31);
    let problems = report["problems"].as_array().unwrap();
    assert_eq!(problems.len(), 1, "{problems:#?}");
    let problem = &problems[0];
    assert_eq!(problem["pages"].as_array().unwrap().len(), 30);
    assert_eq!(problem["points"]["accessibility"], 50.0);
    assert_eq!(problem["fix"], "Describe images.");
    assert_eq!(problem["help"], "https://example.test/alt");
    let causes = problem["causes"].as_array().unwrap();
    assert_eq!(causes.len(), 1, "{causes:#?}");
    assert_eq!(causes[0]["pages"], 30);
    assert_eq!(causes[0]["built"]["line"], 8, "{causes:#?}");
    assert_eq!(causes[0]["source"]["file"], "src/Logo.astro");
    assert_eq!(causes[0]["source"]["line"], 3);
    let shown = text(&site.audit(&[]).stdout);
    assert!(
        shown.contains("Image elements do not have [alt] attributes 30 of 31 pages"),
        "{shown}"
    );
    assert_eq!(
        shown.matches("[alt]").count(),
        1,
        "one line for the template: {shown}"
    );
    assert!(shown.contains("on 30 pages src/Logo.astro:3"), "{shown}");
}

#[test]
fn the_sitemap_decides_the_pages_and_its_gaps_are_findings() {
    let site = Site::new(ONE, &["/", "/a/", "/forgotten/"]);
    site.write(
        "dist/robots.txt",
        "User-agent: *\nSitemap: https://www.site.test/map.xml\n",
    );
    site.write(
        "dist/map.xml",
        "<urlset>\n<url><loc>https://www.site.test/</loc></url>\n<url><loc>https://www.site.test/a</loc></url>\n<url><loc>https://www.site.test/gone/</loc></url>\n</urlset>\n",
    );
    let (_, report) = site.report(&[]);
    assert_eq!(targets(&report), ["/", "/a"]);
    assert_eq!(report["sitemaps"][0], "dist/map.xml");
    let output = site.run_with(&["audit", "web", "--static-only", "--format", "json"], &[]);
    assert_eq!(output.status.code(), Some(1), "a missing page is an error");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let found: Vec<(&str, &str, &str, u64)> = report["static"]
        .as_array()
        .unwrap()
        .iter()
        .map(|found| {
            (
                found["rule"].as_str().unwrap(),
                found["severity"].as_str().unwrap(),
                found["path"].as_str().unwrap(),
                found["line"].as_u64().unwrap(),
            )
        })
        .filter(|(rule, ..)| rule.starts_with("sitemap"))
        .collect();
    assert_eq!(
        found,
        [
            (
                "sitemap-unlisted-page",
                "warn",
                "dist/forgotten/index.html",
                1
            ),
            ("sitemap-missing-page", "error", "dist/map.xml", 4)
        ]
    );
    site.write(
        "rasp.toml",
        &format!("{ONE}[audit.web.static.rules]\nsitemap-missing-page = \"off\"\nsitemap-unlisted-page = \"off\"\nimage-alt = \"off\"\n"),
    );
    let quiet = site.run_with(&["audit", "web", "--static-only"], &[]);
    assert_eq!(quiet.status.code(), Some(0), "{}", text(&quiet.stdout));
    let (_, report) = site.report(&["--sitemap=false"]);
    assert_eq!(targets(&report), ["/", "/a/", "/forgotten/"]);
}

#[test]
fn a_crash_is_retried_once_and_never_loses_the_other_pages() {
    let site = Site::new(ONE, &["/", "/crash-once/", "/crash/", "/gone/", "/z/"]);
    let (code, report) = site.report(&[]);
    assert_eq!(code, Some(1), "{report}");
    assert_eq!(targets(&report), ["/", "/crash-once/", "/z/"]);
    let failed: Vec<&str> = report["failed"]
        .as_array()
        .unwrap()
        .iter()
        .map(|failed| failed["target"].as_str().unwrap())
        .collect();
    assert_eq!(failed, ["/crash/", "/gone/"]);
    assert!(
        report["failed"][0]["message"]
            .as_str()
            .unwrap()
            .contains("Chrome went away"),
        "{report}"
    );
    let tries = |page: &str| {
        site.log()
            .iter()
            .filter(|line| line.starts_with(page))
            .count()
    };
    assert_eq!(tries("/crash/ "), 2, "one retry");
    assert_eq!(tries("/crash-once/ "), 2, "one retry");
    assert_eq!(tries("/gone/ "), 1, "a 404 is not flaky");
    let update = site.audit(&["--update-baseline"]);
    assert_eq!(update.status.code(), Some(2), "{}", text(&update.stderr));
    assert!(
        text(&update.stderr).contains("/crash/ [mobile] failed: http://")
            && text(&update.stderr)
                .contains("/crash/ (mobile): Lighthouse stopped: Chrome went away"),
        "progress names the reason: {}",
        text(&update.stderr)
    );
    assert!(
        text(&update.stderr).contains("the baseline was not written"),
        "{}",
        text(&update.stderr)
    );
    assert!(!site.root().join(".rasp/audit/baseline.json").exists());
}

#[test]
fn a_run_that_hangs_is_stopped() {
    let site = Site::new(ONE, &["/", "/hang/"]);
    let started = std::time::Instant::now();
    let (code, report) = site.report(&["--timeout", "1"]);
    assert_eq!(code, Some(1), "{report}");
    assert_eq!(targets(&report), ["/"]);
    assert!(
        report["failed"][0]["message"]
            .as_str()
            .unwrap()
            .contains("timed out after 1s"),
        "{report}"
    );
    assert!(started.elapsed().as_secs() < 20, "{:?}", started.elapsed());
}

#[test]
fn only_pages_with_changed_files_are_audited_again() {
    let site = Site::new(ONE, &["/", "/a/"]);
    drop(site.report(&[]));
    assert_eq!(site.log().len(), 2);
    let (_, again) = site.report(&[]);
    assert_eq!(site.log().len(), 2, "nothing changed");
    assert_eq!(again["reused"], 2);
    site.page("/a/", "<p>new</p>");
    let (_, changed) = site.report(&[]);
    assert_eq!(changed["reused"], 1);
    assert_eq!(site.log().len(), 3, "one page changed");
    site.write("dist/logo.png", "other");
    drop(site.report(&[]));
    assert_eq!(site.log().len(), 5, "both pages load the logo");
    drop(site.report(&["--no-cache"]));
    assert_eq!(site.log().len(), 7, "opt out");
    drop(site.report(&["--runs", "2"]));
    assert_eq!(site.log().len(), 11, "other settings");
}

#[test]
fn include_exclude_and_sample_are_told_in_the_report() {
    let site = Site::new(ONE, &["/", "/blog/a/", "/blog/b/", "/blog/c/", "/draft/x/"]);
    let (_, report) = site.report(&["--sample", "1", "--exclude", "/draft/**"]);
    assert_eq!(report["results"].as_array().unwrap().len(), 2, "{report}");
    let reasons: Vec<&str> = report["left_out"]
        .as_array()
        .unwrap()
        .iter()
        .map(|left| left["reason"].as_str().unwrap())
        .collect();
    assert_eq!(reasons, ["exclude", "sample", "sample"]);
    let shown = text(&site.audit(&["--sample", "1"]).stdout);
    assert!(
        shown.contains("2 pages left out by the sample: /blog/* (2)"),
        "{shown}"
    );
    let none = site.audit(&["--include", "/nothing/**"]);
    assert_eq!(none.status.code(), Some(2), "{}", text(&none.stdout));
    assert!(
        text(&none.stderr).contains("no page is left"),
        "{}",
        text(&none.stderr)
    );
}

#[test]
fn budgets_and_baselines_work_per_page_group_and_site() {
    let config = format!(
        "{ONE}[audit.web.budgets]\nperformance = 0.9\n[audit.web.page-budgets.\"/slow/**\"]\nperformance = 0.5\n[audit.web.group-budgets.\"/blog/*\"]\naccessibility = 0.95\n[audit.web.site-budgets]\nseo = 1\n"
    );
    let site = Site::new(&config, &["/", "/slow/", "/blog/a/", "/blog/b/"]);
    let (code, report) = site.report(&["--update-baseline"]);
    assert_eq!(code, Some(1), "{report}");
    let findings = report["findings"].as_array().unwrap();
    assert_eq!(findings.len(), 1, "{findings:#?}");
    assert_eq!(findings[0]["scope"], "group");
    assert_eq!(findings[0]["target"], "/blog/*");
    let saved: Value = serde_json::from_str(
        &std::fs::read_to_string(site.root().join(".rasp/audit/baseline.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(
        saved["groups"]["/blog/* [mobile]"]["scores"]["performance"],
        0.95
    );
    assert_eq!(saved["site"]["all pages [mobile]"]["scores"]["seo"], 1.0);
    assert_eq!(saved["problems"]["image-alt"], 2);
    site.write(
        "dist/blog/c/index.html",
        "<!doctype html><html lang=en><title>c</title><body>c</body></html>",
    );
    let output = site.run_with(
        &[
            "audit",
            "web",
            "--chrome",
            "fake-chrome",
            "--no-static",
            "--no-cache",
            "--format",
            "json",
        ],
        &[("FAKE_SLOW", "0.4")],
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let kinds: Vec<(&str, &str)> = report["findings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|found| {
            (
                found["kind"].as_str().unwrap(),
                found["target"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        kinds,
        [
            ("budget", "/slow/"),
            ("regression", "/slow/"),
            ("budget", "/blog/*")
        ],
        "{report}"
    );
    assert_eq!(report["changes"]["scores"][0]["target"], "/slow/");
    assert_eq!(report["changes"]["problems"][0]["before"], 2);
    assert_eq!(report["changes"]["problems"][0]["now"], 3);
    assert_eq!(report["changes"]["new_pages"][0], "/blog/c/");
}

#[test]
fn shards_join_to_the_same_report_as_one_run() {
    let pages = ["/", "/slow/", "/blog/a/", "/blog/b/", "/blog/c/"];
    let site = Site::new(
        &format!("{ONE}[audit.web.site-budgets]\nperformance = 1\n"),
        &pages,
    );
    let (_, whole) = site.report(&["--no-cache"]);
    for shard in ["1/3", "2/3", "3/3"] {
        let dir = format!("shards/{}", shard.replace('/', "-"));
        let output = site.audit(&["--no-cache", "--shard", shard, "--report-dir", &dir]);
        assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    }
    let output = site.run_with(&["audit", "merge", "shards", "--format", "json"], &[]);
    assert_eq!(output.status.code(), Some(1), "{}", text(&output.stderr));
    let merged: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(targets(&merged), targets(&whole));
    for key in ["findings", "medians", "passed", "left_out", "sites"] {
        assert_eq!(merged[key], whole[key], "{key}");
    }
    assert_eq!(
        merged["problems"][0]["pages"],
        whole["problems"][0]["pages"]
    );
    assert_eq!(merged["problems"][0]["causes"][0]["pages"], 3);
    std::fs::remove_dir_all(site.root().join("shards/2-3")).unwrap();
    let output = site.run_with(&["audit", "merge", "shards"], &[]);
    assert_eq!(output.status.code(), Some(2));
    assert!(
        text(&output.stderr).contains("1 shard missing: 2/3"),
        "{}",
        text(&output.stderr)
    );
    for (flag, value) in [("--update-baseline", None), ("--post", Some("github"))] {
        let mut args = vec!["--shard", "1/3", flag];
        args.extend(value);
        let output = site.audit(&args);
        assert_eq!(output.status.code(), Some(2), "{flag}");
        assert!(text(&output.stderr).contains("rasp audit merge"), "{flag}");
    }
}

#[test]
fn reports_are_written_as_json_markdown_and_one_offline_page() {
    let site = Site::new(ONE, &["/", "/blog/a/", "/blog/b/"]);
    drop(site.audit(&["--report-dir", "out"]));
    let html = std::fs::read_to_string(site.root().join("out/report.html")).unwrap();
    assert!(html.contains("Image elements do not have [alt]"), "{html}");
    for loaded in ["<script", "<link", "src=\"http", "@import", "url("] {
        assert!(!html.contains(loaded), "{loaded}");
    }
    let markdown = std::fs::read_to_string(site.root().join("out/report.md")).unwrap();
    assert!(
        markdown.contains("| -50.0 accessibility | [Image elements"),
        "{markdown}"
    );
}

type Requests = Arc<Mutex<Vec<(String, bool)>>>;

fn live(protected: Option<&'static str>) -> (String, Requests) {
    let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let base = format!("http://{}", server.server_addr().to_ip().unwrap());
    let seen = Requests::default();
    let log = Arc::clone(&seen);
    drop(std::thread::spawn(move || {
        for request in server.incoming_requests() {
            let allowed = protected.is_none_or(|secret| {
                request
                    .headers()
                    .iter()
                    .any(|header| header.field.equiv("x-bypass") && header.value.as_str() == secret)
            });
            log.lock()
                .unwrap()
                .push((request.url().to_owned(), allowed));
            if request.url() == "/moved/" {
                let to = tiny_http::Header::from_bytes("location", "/a/").unwrap();
                let moved = tiny_http::Response::empty(302).with_header(to);
                drop(request.respond(moved));
                continue;
            }
            let (status, body) = match (allowed, request.url()) {
                (_, "/broken/") => (500, "no"),
                (false, _) => (401, "no"),
                (true, "/sitemap.xml") => (
                    200,
                    "<urlset><url><loc>https://prod.test/</loc></url><url><loc>https://prod.test/a/</loc></url></urlset>",
                ),
                (true, "/" | "/a/") => (
                    200,
                    "<!doctype html><html lang=en><head><meta name=viewport content=width=device-width><title>x</title></head></html>",
                ),
                _ => (404, "no"),
            };
            drop(request.respond(tiny_http::Response::from_string(body).with_status_code(status)));
        }
    }));
    (base, seen)
}

#[test]
fn a_live_site_is_found_through_its_sitemap_and_a_protected_one_with_a_header() {
    const SECRET: &str = "hunter2-very-secret";
    let site = Site::new("[audit.web]\nruns = 1\nform-factors = [\"mobile\"]\n", &[]);
    let (base, _) = live(Some(SECRET));
    let args = |more: &[&'static str]| {
        let mut all = vec![
            "audit",
            "web",
            "--sitemap",
            "--chrome",
            "fake-chrome",
            "--report-dir",
            "out",
        ];
        all.extend_from_slice(more);
        all
    };
    let mut with = args(&[
        "--header-env",
        "x-bypass=PREVIEW_SECRET",
        "--format",
        "json",
    ]);
    with.push(&base);
    let output = site.run_with(&with, &[("PREVIEW_SECRET", SECRET)]);
    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(targets(&report), ["/", "/a/"]);
    assert!(
        site.log().iter().all(|line| line.contains(SECRET)),
        "Lighthouse got the header"
    );
    let warning = &report["results"][0]["warnings"][0];
    assert!(
        warning.as_str().unwrap().contains("seen x-bypass:"),
        "{warning}"
    );
    let mut shown = text(&output.stdout) + &text(&output.stderr);
    for file in ["report.json", "report.md", "report.html"] {
        shown.push_str(&std::fs::read_to_string(site.root().join("out").join(file)).unwrap());
    }
    assert!(!shown.contains(SECRET), "the value is never shown");
    let mut crashing = args(&[
        "--header-env",
        "x-bypass=PREVIEW_SECRET",
        "--page",
        "/crash/",
    ]);
    crashing.push(&base);
    let output = site.run_with(&crashing, &[("PREVIEW_SECRET", SECRET)]);
    assert_eq!(output.status.code(), Some(1));
    let shown = text(&output.stdout) + &text(&output.stderr);
    assert!(shown.contains("Chrome went away"), "{shown}");
    assert!(!shown.contains(SECRET), "{shown}");
    let mut without = args(&[]);
    without.push(&base);
    let output = site.run_with(&without, &[]);
    assert_eq!(output.status.code(), Some(2), "{}", text(&output.stdout));
    assert!(
        text(&output.stderr).contains("401"),
        "{}",
        text(&output.stderr)
    );
    let mut pasted = args(&["--header-env", "x-bypass=hunter2-very-secret"]);
    pasted.push(&base);
    let output = site.run_with(&pasted, &[]);
    assert_eq!(output.status.code(), Some(2));
    assert!(
        !text(&output.stderr).contains(SECRET),
        "a pasted value is not echoed"
    );
}

fn saved_results(site: &Site) -> usize {
    let entries = std::fs::read_dir(site.root().join(".rasp/cache/audit"));
    entries
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.path().extension().is_some_and(|e| e == "json"))
        .count()
}

#[test]
fn an_interrupted_live_run_continues_and_a_finished_one_starts_again() {
    let site = Site::new("[audit.web]\nruns = 1\nform-factors = [\"mobile\"]\n", &[]);
    let (base, _) = live(None);
    let run = || site.audit(&["--sitemap", "--format", "json", &base]);
    drop(run());
    assert_eq!(site.log().len(), 2);
    assert_eq!(
        saved_results(&site),
        0,
        "a finished run keeps nothing of a live site"
    );
    drop(run());
    assert_eq!(site.log().len(), 4, "a live site may have changed");
}

#[test]
fn a_run_that_is_killed_keeps_its_results() {
    let site = Site::new(ONE, &["/", "/a/", "/hang/"]);
    let mut child = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["audit", "web", "--chrome", "fake-chrome", "--no-static"])
        .current_dir(site.root())
        .env_remove("RASP_CACHE_DIR")
        .env("RASP_LIGHTHOUSE", site.root().join("fake"))
        .env("TMPDIR", site.root())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    for _ in 0..200 {
        let hangs = site.log().iter().any(|line| line.starts_with("/hang/"));
        if hangs && saved_results(&site) == 2 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    child.kill().unwrap();
    drop(child.wait());
    let before = site.log().len();
    std::fs::remove_dir_all(site.root().join("dist/hang")).unwrap();
    let (code, report) = site.report(&[]);
    assert_eq!(code, Some(0), "{report}");
    assert_eq!(report["reused"], 2, "{report}");
    assert_eq!(site.log().len(), before, "nothing runs twice");
}

#[test]
fn urls_from_adds_pages_with_names_and_budgets() {
    let site = Site::new(
        &format!("{ONE}urls-from = [\"more.json\"]\n"),
        &["/", "/slow/"],
    );
    site.write(
        "more.json",
        r#"[{"url": "/slow/", "name": "The slow one", "budgets": {"performance": 0.9}}]"#,
    );
    let (code, report) = site.report(&[]);
    assert_eq!(code, Some(1), "{report}");
    assert_eq!(report["results"][0]["name"], "The slow one");
    assert_eq!(report["findings"][0]["target"], "/slow/");
    site.write("more.json", r#"[{"link": "/slow/"}]"#);
    let output = site.audit(&[]);
    assert_eq!(output.status.code(), Some(2));
    assert!(
        text(&output.stderr).contains("more.json: entry 1: unknown field `link`"),
        "{}",
        text(&output.stderr)
    );
}

#[test]
fn a_page_that_leaves_or_is_rebuilt_during_its_audit_is_not_unchanged() {
    let site = Site::new(ONE, &["/leaves/", "/rebuilt/"]);
    let (code, report) = site.report(&[]);
    assert_eq!(report["reused"], 0, "{report}");
    assert_eq!(code, Some(1), "{report}");
    assert_eq!(targets(&report), ["/rebuilt/"]);
    let failed = &report["failed"][0];
    assert_eq!(failed["target"], "/leaves/");
    assert!(
        failed["message"]
            .as_str()
            .unwrap()
            .contains("ends on https://elsewhere.test/"),
        "{failed}"
    );
    let (_, report) = site.report(&[]);
    assert_eq!(report["reused"], 1, "the rebuilt page runs again: {report}");
    site.page("/leaves/", "<p>changed</p>");
    let (_, report) = site.report(&[]);
    assert_eq!(report["reused"], 1, "only the rebuilt one: {report}");
}

#[test]
fn budgets_of_the_site_and_a_group_hold_for_a_single_page() {
    for table in ["site-budgets", "group-budgets.\"/slow/\""] {
        let site = Site::new(
            &format!("{ONE}[audit.web.{table}]\nperformance = 0.9\n"),
            &["/slow/"],
        );
        let (code, report) = site.report(&[]);
        assert_eq!(code, Some(1), "{table}: {report}");
        assert_eq!(report["findings"].as_array().unwrap().len(), 1, "{report}");
    }
}

#[test]
fn two_folders_keep_their_pages_apart() {
    let site = Site::new(ONE, &["/"]);
    let page = std::fs::read_to_string(site.root().join("dist/index.html")).unwrap();
    site.write("other/index.html", &page);
    let run = |more: &[&str]| {
        let mut args = vec!["dist", "other", "--format", "json"];
        args.extend_from_slice(more);
        let output = site.audit(&args);
        assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    let report = run(&["--update-baseline"]);
    assert_eq!(targets(&report), ["dist/", "other/"]);
    assert_eq!(run(&[])["findings"].as_array().unwrap().len(), 0);
}

#[test]
fn a_sitemap_cannot_write_workflow_commands() {
    let site = Site::new(ONE, &["/"]);
    site.write(
        "dist/sitemap.xml",
        "<urlset><url><loc>https://prod.test/</loc></url><url><loc>ftp://x\n::error file=pwned.rs::injected\n::add-mask::audit</loc></url></urlset>",
    );
    let output = site.audit(&["--format", "github"]);
    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    let shown = text(&output.stdout) + &text(&output.stderr);
    assert!(shown.contains("injected"), "the note is there: {shown}");
    assert!(
        !shown
            .lines()
            .any(|line| line.trim_start().starts_with("::")),
        "{shown}"
    );
}

#[test]
fn page_text_cannot_write_to_the_terminal_or_the_report() {
    let site = Site::new("", &[]);
    site.page(
        "/a`![x](https:__evil.test_p.png)@user`/",
        "<img src=\"&#13;::stop-commands::x\"><img src=\"&#27;]0;title&#7;\">",
    );
    let output = site.run_with(
        &[
            "audit",
            "web",
            "--static-only",
            "--report-dir",
            "out",
            "dist",
        ],
        &[("GITHUB_ACTIONS", "true")],
    );
    let shown = text(&output.stdout) + &text(&output.stderr);
    let saved = std::fs::read_to_string(site.root().join("out/report.md")).unwrap();
    for text in [&shown, &saved] {
        assert!(text.contains("stop-commands"), "{text}");
        assert!(!text.contains(['\r', '\u{1b}', '\u{7}']), "{text:?}");
    }
    assert!(!saved.contains("a`!["), "{saved}");
}

#[test]
fn an_audit_of_nothing_is_an_error() {
    let site = Site::new("", &["/"]);
    let (base, _) = live(None);
    let only = ["audit", "web", "--static-only"];
    let run = |more: &[&str]| {
        let output = site.run_with(&[&only[..], more].concat(), &[]);
        (output.status.code(), text(&output.stderr))
    };
    let (code, shown) = run(&["--sitemap", "--include", "/typo/**", &base]);
    assert_eq!(code, Some(2), "{shown}");
    assert!(shown.contains("no page is left"), "{shown}");
    for (config, reason) in [
        ("[audit.web.static]\nenabled = false\n", "nothing to do"),
        ("[audit.web]\nform-factors = []\n", "form-factors"),
    ] {
        site.write("rasp.toml", config);
        let (code, shown) = run(&["dist"]);
        assert_eq!(code, Some(2), "{shown}");
        assert!(shown.contains(reason), "{shown}");
    }
}

#[test]
fn a_page_that_redirects_to_a_login_is_not_scored_as_itself() {
    let site = Site::new("[audit.web]\nruns = 1\nform-factors = [\"mobile\"]\n", &[]);
    let (base, _) = live(None);
    let (code, report) = site.report(&["--page", "/login/", "--page", "/a/", &base]);
    assert_eq!(code, Some(1), "{report}");
    assert_eq!(targets(&report), ["/a/"]);
    assert_eq!(report["failed"][0]["target"], "/login/", "{report}");
    assert!(
        report["failed"][0]["message"]
            .as_str()
            .unwrap()
            .starts_with("it ends on /signin/, so"),
        "{report}"
    );
    let (code, report) = site.report(&[&format!("{base}/login/")]);
    assert_eq!(code, Some(1), "also when it is the only page: {report}");
    let folder = Site::new(ONE, &["/", "/login/"]);
    let (code, report) = folder.report(&[]);
    assert_eq!(code, Some(1), "also in a folder: {report}");
    assert_eq!(report["failed"][0]["target"], "/login/", "{report}");
    folder.write(
        "rasp.toml",
        &format!("{ONE}allow-redirects = [\"/login/\"]\n"),
    );
    let (code, report) = folder.report(&[]);
    assert_eq!(code, Some(0), "unless the config allows it: {report}");
    assert_eq!(targets(&report), ["/", "/login/"]);
}

#[test]
fn a_static_audit_of_a_site_that_does_not_answer_fails() {
    let site = Site::new("", &[]);
    let output = site.run_with(
        &["audit", "web", "--static-only", "http://127.0.0.1:9/"],
        &[],
    );
    assert_eq!(output.status.code(), Some(1), "{}", text(&output.stdout));
    assert!(text(&output.stdout).contains("could not be audited: cannot fetch"));
}

#[test]
fn every_page_of_a_static_audit_that_answers_an_error_has_failed() {
    let site = Site::new("", &[]);
    let (base, _) = live(None);
    let output = site.run_with(
        &[
            "audit",
            "web",
            "--static-only",
            "--format",
            "json",
            "--page",
            "/a/",
            "--page",
            "/broken/",
            "--page",
            "/moved/",
            &base,
        ],
        &[],
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(output.status.code(), Some(1), "{report}");
    assert_eq!(report["passed"], false);
    assert_eq!(report["static_pages"], 1, "{report}");
    let failed = |index: usize| {
        let failed = &report["failed"][index];
        (
            failed["target"].as_str().unwrap(),
            failed["message"].as_str().unwrap(),
        )
    };
    assert_eq!(failed(0).0, "/broken/");
    assert!(failed(0).1.contains("500"), "{report}");
    assert_eq!(failed(1).0, "/moved/");
    assert!(failed(1).1.starts_with("it ends on /a/"), "{report}");
}

#[test]
fn a_short_header_value_does_not_damage_the_report() {
    let site = Site::new("[audit.web]\nruns = 1\nform-factors = [\"mobile\"]\n", &[]);
    let (base, _) = live(Some("1"));
    let output = site.run_with(
        &[
            "audit",
            "web",
            "--chrome",
            "fake-chrome",
            "--sitemap",
            "--format",
            "json",
            "--header-env",
            "x-bypass=PREVIEW_SECRET",
            &base,
        ],
        &[("PREVIEW_SECRET", "1")],
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(output.status.code(), Some(0), "{report}");
    assert_eq!(targets(&report), ["/", "/a/"]);
    assert_eq!(report["results"][0]["median"]["scores"]["seo"], 1.0);
    assert_eq!(report["results"][0]["warnings"][0], "seen x-bypass:***");
}

#[test]
fn a_header_value_like_a_word_of_the_report_keeps_scores_and_regressions() {
    let site = Site::new("[audit.web]\nruns = 1\nform-factors = [\"mobile\"]\n", &[]);
    let (base, _) = live(None);
    for value in ["mobile", "performance"] {
        let slow = format!("/slow/?for={value}");
        let run = |more: &[&str], score: &str| {
            let mut args = vec!["audit", "web", "--chrome", "fake-chrome", "--no-static"];
            args.extend_from_slice(&["--format", "json", "--header-env", "x-kind=KIND"]);
            args.extend_from_slice(&["--page", "/a/", "--page", &slow, &base]);
            args.extend_from_slice(more);
            let output = site.run_with(&args, &[("KIND", value), ("FAKE_SLOW", score)]);
            let report: Value = serde_json::from_slice(&output.stdout).unwrap_or_default();
            (output, report)
        };
        let (output, report) = run(&["--update-baseline"], "0.95");
        assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
        assert_eq!(targets(&report), ["/a/", "/slow/?for=***"]);
        assert_eq!(report["results"][1]["form_factor"], "mobile");
        assert_eq!(
            report["results"][1]["median"]["scores"]["performance"],
            0.95
        );
        let (output, report) = run(&[], "0.5");
        assert_eq!(output.status.code(), Some(1), "{report}");
        assert!(
            report["findings"]
                .as_array()
                .unwrap()
                .iter()
                .any(|found| found["target"] == "/slow/?for=***" && found["kind"] == "regression"),
            "{report}"
        );
    }
}

#[test]
fn a_changed_file_on_another_server_starts_the_audit_again() {
    let site = Site::new(ONE, &["/"]);
    let version = Arc::new(Mutex::new("one"));
    let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let cdn = format!("http://{}/lib.js", server.server_addr().to_ip().unwrap());
    let shown = Arc::clone(&version);
    drop(std::thread::spawn(move || {
        for request in server.incoming_requests() {
            let body = *shown.lock().unwrap();
            drop(request.respond(tiny_http::Response::from_string(body)));
        }
    }));
    let run = |cdn: &str| {
        let args = ["audit", "web", "--chrome", "fake-chrome", "--no-static"];
        let output = site.run_with(&args, &[("FAKE_CDN", cdn)]);
        assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
        site.log().len()
    };
    assert_eq!(run(&cdn), 1);
    assert_eq!(run(&cdn), 1, "the same file");
    *version.lock().unwrap() = "two";
    assert_eq!(run(&cdn), 2, "another file");
    let closed = "http://127.0.0.1:9/gone.js";
    site.page("/", "<p>new</p>");
    assert_eq!(run(closed), 3);
    assert_eq!(run(closed), 4, "nobody can tell whether it changed");
}

#[test]
fn a_page_budget_can_name_one_of_several_sites() {
    let site = Site::new(
        "[audit.web]\nruns = 1\nform-factors = [\"mobile\"]\n[audit.web.page-budgets.\"other/slow/\"]\nperformance = 0.9\n",
        &["/slow/"],
    );
    let page = std::fs::read_to_string(site.root().join("dist/slow/index.html")).unwrap();
    site.write("other/slow/index.html", &page);
    let (code, report) = site.report(&["dist", "other"]);
    assert_eq!(code, Some(1), "{report}");
    assert_eq!(report["findings"].as_array().unwrap().len(), 1, "{report}");
    assert_eq!(report["findings"][0]["target"], "other/slow/");
}

#[test]
fn a_timeout_and_a_signal_end_everything_the_audit_started() {
    let site = Site::new(ONE, &["/hang/"]);
    let marker = site.root().join("fake").display().to_string();
    let running = || {
        let output = Command::new("ps")
            .args(["-axww", "-o", "args="])
            .output()
            .unwrap();
        let lines = text(&output.stdout);
        let ours = lines.lines().filter(|line| line.contains(&marker));
        ours.map(str::to_owned).collect::<Vec<_>>()
    };
    let left = || running().len();
    let scratch = tempfile::tempdir_in("/tmp").unwrap();
    let long = scratch.path().join("a-long-name".repeat(5));
    std::fs::create_dir_all(&long).unwrap();
    drop(site.audit(&["--timeout", "1"]));
    assert_eq!(left(), 0, "after a timeout");
    for (signal, temporary, parent) in [
        ("-INT", scratch.path(), scratch.path()),
        ("-TERM", scratch.path(), scratch.path()),
        ("-INT", &long, Path::new("/tmp")),
        ("-TERM", &long, Path::new("/tmp")),
    ] {
        std::fs::remove_file(site.root().join("log")).unwrap();
        let mut child = Command::new(env!("CARGO_BIN_EXE_rasp"))
            .args(["audit", "web", "--chrome", "fake-chrome", "--no-static"])
            .current_dir(site.root())
            .env("RASP_LIGHTHOUSE", site.root().join("fake"))
            .env("TMPDIR", temporary)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let settles = |ready: &dyn Fn() -> bool| {
            let mut times = 0;
            for _ in 0..200 {
                times = if ready() { times + 1 } else { 0 };
                if times == 3 {
                    return true;
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            false
        };
        assert!(
            settles(&|| left() >= 2),
            "the program and what it started run"
        );
        let folder = running()
            .iter()
            .filter_map(|line| line.split_once("fake-chrome "))
            .map(|(_, folder)| Path::new(folder.trim()).to_path_buf())
            .next()
            .unwrap();
        assert_eq!(folder.parent(), Some(parent));
        assert!(folder.is_dir(), "it has a folder");
        let pid = child.id().to_string();
        assert!(
            Command::new("kill")
                .args([signal, &pid])
                .status()
                .unwrap()
                .success()
        );
        drop(child.wait());
        assert!(settles(&|| left() == 0), "after {signal}");
        assert!(!folder.exists(), "after {signal}: {}", folder.display());
        let kept = std::fs::read_dir(scratch.path()).unwrap().count();
        assert_eq!(kept, 1, "only the long folder is left");
    }
}

#[test]
fn a_run_with_a_header_does_not_continue_one_without() {
    let site = Site::new(
        "[audit.web]\nruns = 1\nform-factors = [\"mobile\"]\njobs = 1\n",
        &[],
    );
    let (base, _) = live(None);
    let mut child = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["audit", "web", "--chrome", "fake-chrome", "--no-static"])
        .args(["--page", "/a/", "--page", "/hang/", &base])
        .current_dir(site.root())
        .env_remove("RASP_CACHE_DIR")
        .env("RASP_LIGHTHOUSE", site.root().join("fake"))
        .env("TMPDIR", site.root())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    for _ in 0..200 {
        if site.log().iter().any(|line| line.starts_with("/hang/")) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    child.kill().unwrap();
    drop(child.wait());
    let run = |more: &[&str], env: &[(&str, &str)]| {
        let mut args = vec!["audit", "web", "--chrome", "fake-chrome", "--no-static"];
        args.extend_from_slice(&["--page", "/a/", &base]);
        args.extend_from_slice(more);
        assert_eq!(site.run_with(&args, env).status.code(), Some(0));
        site.log().len()
    };
    let before = site.log().len();
    let header = ["--header-env", "x-bypass=PREVIEW_SECRET"];
    assert_eq!(run(&header, &[("PREVIEW_SECRET", "hunter2")]), before + 1);
}

#[test]
fn a_folder_with_a_broken_sitemap_is_audited_whole() {
    let site = Site::new(ONE, &["/", "/one/", "/two/"]);
    site.write(
        "dist/sitemap.xml",
        "<sitemapindex><sitemap><loc>https://a.test/one.xml</loc></sitemap><sitemap><loc>https://a.test/gone.xml</loc></sitemap></sitemapindex>",
    );
    site.write(
        "dist/one.xml",
        "<urlset><url><loc>https://a.test/one/</loc></url></urlset>",
    );
    let (_, report) = site.report(&[]);
    assert_eq!(targets(&report), ["/", "/one/", "/two/"], "{report}");
    assert!(report["notes"].to_string().contains("gone.xml"), "{report}");
}

#[test]
fn the_home_page_is_audited_when_the_sitemap_forgets_it() {
    let site = Site::new(ONE, &["/", "/a/", "/copy/"]);
    let canonical = |path: &str, to: &str| {
        let file = format!("dist{path}index.html");
        let page = std::fs::read_to_string(site.root().join(&file)).unwrap();
        let link = format!("<link rel=\"canonical\" href=\"{to}\">\n</head>");
        site.write(&file, &page.replace("</head>", &link));
    };
    canonical("/", "https://a.test/");
    canonical("/copy/", "https://a.test/a/");
    site.write(
        "dist/sitemap.xml",
        "<urlset><url><loc>https://a.test/a/</loc></url></urlset>",
    );
    let (_, report) = site.report(&[]);
    assert_eq!(targets(&report), ["/", "/a/"], "{report}");
    assert!(
        report["left_out"].to_string().contains("copy"),
        "a page that is not audited is named: {report}"
    );
}

#[test]
fn lighthouse_gets_no_secret_from_the_environment() {
    let site = Site::new(ONE, &["/"]);
    let output = site.run_with(
        &["audit", "web", "--chrome", "fake-chrome", "--no-static"],
        &[
            ("GITHUB_TOKEN", "hunter2-token"),
            ("PREVIEW_SECRET", "hunter2-preview"),
            ("SOMETHING_NEW", "hunter2-new"),
            ("LC_TIME", "C"),
            ("https_proxy", "http://127.0.0.1:9"),
        ],
    );
    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    let given = std::fs::read_to_string(site.root().join("log.env")).unwrap();
    assert!(!given.contains("hunter2"), "{given}");
    for kept in ["PATH=", "LC_TIME=C", "https_proxy=", "TMPDIR="] {
        assert!(
            given.lines().any(|line| line.starts_with(kept)),
            "{kept}: {given}"
        );
    }
}
