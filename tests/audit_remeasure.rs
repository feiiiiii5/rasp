#![cfg(unix)]

use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::process::{Command, Output};

use serde_json::Value;

const FAKE: &str = r#"#!/bin/sh
here=$(dirname "$0")
while IFS= read -r line; do
url=$(printf '%s' "$line" | sed 's/.*"url":"\([^"]*\)".*/\1/')
path="/${url#http://*/}"
echo "$path" >> "$here/log"
try=$(grep -cx "$path" "$here/log")
script="$here/script/$(printf '%s' "$path" | tr -d /)"
[ -f "$script" ] || script="$here/script/steady"
step=$(sed -n "${try}p" "$script")
[ -n "$step" ] || step=$(tail -n 1 "$script")
performance=1 accessibility=1 practices=1 seo=1 lcp=1000 size=10 network=network-requests final="$url" extra=
grep -q 'http://127.0.0.1:1/' "$here/dist${path}index.html" 2>/dev/null &&
  extra=',{"url":"http://127.0.0.1:1/x.js","resourceType":"Script","transferSize":0}'
for value in $step; do
case "$value" in
  die) echo "Chrome went away" >&2; exit 1 ;;
  wait) sleep 20 ;;
  pause) sleep 0.1 ;;
  login) final="${url%"$path"}/login/" ;;
  redraw) echo new >> "$here/dist/logo.png" ;;
  remove) rm "$here/dist/logo.png" ;;
  swap) echo new > "$here/new.png"; touch -t 202001010000 "$here/new.png"; mv "$here/new.png" "$here/dist/logo.png" ;;
  rebuild) echo '<p>new</p>' >> "$here/dist${path}index.html" ;;
  *) eval "$value" ;;
esac
done
tr -d '\n' <<JSON
{"report":{"lighthouseVersion":"13.9.0","requestedUrl":"$url","finalDisplayedUrl":"$final","runWarnings":[],
"categories":{"performance":{"score":$performance,"auditRefs":[]},"accessibility":{"score":$accessibility,"auditRefs":[]},
"best-practices":{"score":$practices,"auditRefs":[]},"seo":{"score":$seo,"auditRefs":[]}},
"audits":{"largest-contentful-paint":{"numericValue":$lcp},
"$network":{"details":{"items":[{"url":"$url","statusCode":200,"resourceType":"Document","transferSize":2048},{"url":"${url%"$path"}/logo.png","statusCode":200,"resourceType":"Image","transferSize":$size}$extra]}}}}}
JSON
echo
done
"#;

const PAGE: &str = "<!doctype html>\n<html lang=\"en\">\n<head>\n<meta name=\"viewport\" content=\"width=device-width\">\n<title>x</title>\n</head>\n<body>\n<img src=\"/logo.png\" alt=\"x\">\n</body>\n</html>\n";
const BELOW: &str = "performance score 94 is below the budget 95";

struct Site {
    dir: tempfile::TempDir,
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn config(runs: usize, budgets: &str) -> String {
    format!(
        "[audit.web]\ndir = \"dist\"\nruns = {runs}\nform-factors = [\"mobile\"]\n[audit.web.budgets]\n{budgets}\n"
    )
}

impl Site {
    fn new(config: &str, pages: &[(&str, &[&str])]) -> Self {
        let site = Self {
            dir: tempfile::tempdir().unwrap(),
        };
        std::fs::create_dir_all(site.root().join(".git")).unwrap();
        site.write("rasp.toml", config);
        site.write("dist/logo.png", "png");
        site.write("fake-chrome", "");
        site.write("script/steady", "performance=1\n");
        site.write("fake", FAKE);
        let runs = std::fs::Permissions::from_mode(0o755);
        std::fs::set_permissions(site.root().join("fake"), runs).unwrap();
        for (page, steps) in pages {
            site.write(&format!("dist{page}index.html"), PAGE);
            if !steps.is_empty() {
                site.script(page, steps);
            }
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

    fn read(&self, path: &str) -> String {
        std::fs::read_to_string(self.root().join(path)).unwrap()
    }

    fn script(&self, page: &str, steps: &[&str]) {
        let name = page.replace('/', "");
        self.write(&format!("script/{name}"), &(steps.join("\n") + "\n"));
    }

    fn command(&self, args: &[&str]) -> Command {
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
        _ = command
            .args(args)
            .current_dir(self.root())
            .env("NO_COLOR", "1")
            .env("RASP_LIGHTHOUSE", self.root().join("fake"));
        command
    }

    fn rasp(&self, args: &[&str]) -> Output {
        self.command(args).output().unwrap()
    }

    fn audit(&self, args: &[&str]) -> Output {
        let mut all = vec!["audit", "web", "--chrome", "fake-chrome", "--no-static"];
        all.extend_from_slice(args);
        self.rasp(&all)
    }

    fn runs(&self) -> usize {
        std::fs::read_to_string(self.root().join("log"))
            .unwrap_or_default()
            .lines()
            .count()
    }

    fn step(&self, args: &[&str]) -> Step {
        let before = self.runs();
        let mut all = vec!["--format", "json"];
        all.extend_from_slice(args);
        let output = self.audit(&all);
        let told = text(&output.stderr);
        Step {
            code: output.status.code(),
            runs: self.runs() - before,
            report: serde_json::from_slice(&output.stdout)
                .unwrap_or_else(|error| panic!("{error}: {told}")),
            told,
        }
    }
}

#[derive(Debug)]
struct Step {
    code: Option<i32>,
    runs: usize,
    report: Value,
    told: String,
}

impl Step {
    fn result(&self, page: &str) -> &Value {
        let mut results = self.report["results"].as_array().unwrap().iter();
        results.find(|result| result["target"] == page).unwrap()
    }

    fn performance(&self, page: &str) -> f64 {
        self.result(page)["median"]["scores"]["performance"]
            .as_f64()
            .unwrap()
    }

    fn failures(&self) -> Vec<&str> {
        self.report["findings"]
            .as_array()
            .unwrap()
            .iter()
            .map(|finding| finding["message"].as_str().unwrap())
            .collect()
    }
}

#[test]
fn what_comes_out_the_same_every_time_is_measured_once() {
    for (budget, failure) in [
        ("seo = 0.95", "SEO score 90 is below the budget 95"),
        (
            "accessibility = 0.95",
            "accessibility score 90 is below the budget 95",
        ),
        (
            "best-practices = 0.95",
            "best practices score 90 is below the budget 95",
        ),
        (
            "resources = { image = { size = \"5 B\" } }",
            "image transfer size 10 B is over the budget 5 B",
        ),
        (
            "resources = { total = { count = 1 } }",
            "total requests 2 are over the budget 1",
        ),
    ] {
        let page = ["accessibility=0.9 practices=0.9 seo=0.9"];
        let site = Site::new(&config(1, budget), &[("/a/", &page)]);
        for (runs, reused) in [(1, 0), (0, 1)] {
            let step = site.step(&[]);
            assert_eq!(step.code, Some(1), "{step:?}");
            assert_eq!(step.failures(), [failure]);
            assert_eq!(step.runs, runs, "{budget}: {step:?}");
            assert_eq!(step.report["reused"], reused, "{budget}");
            assert!(step.result("/a/").get("measured_again").is_none());
        }
    }
}

#[test]
fn a_page_that_fails_gets_the_median_of_both_measurements() {
    let slow = ["performance=0.94", "performance=1"];
    let site = Site::new(
        &config(1, "performance = 0.95"),
        &[("/a/", &slow), ("/steady/", &[])],
    );
    let output = site.audit(&["--report-dir", "out"]);
    let (shown, told) = (text(&output.stdout), text(&output.stderr));
    assert_eq!(output.status.code(), Some(0), "{shown}{told}");
    assert!(
        told.contains(&format!(
            "rasp audit: /a/ [mobile] is measured again, because its first result failed: {BELOW}"
        )),
        "{told}"
    );
    let line = "/a/ [mobile] was measured again: performance 94, then 100, so 97 counts";
    assert!(shown.contains(line), "{shown}");
    assert!(
        site.read("out/report.html").contains(line),
        "{}",
        site.read("out/report.html")
    );
    let markdown = site.read("out/report.md");
    assert!(
        markdown.contains("### Measured again")
            && markdown.contains("median of 1 run(s) (2 for a page measured again)")
            && markdown.contains("performance 94, then 100, so 97 counts"),
        "{markdown}"
    );
    let report: Value = serde_json::from_str(&site.read("out/report.json")).unwrap();
    let again = &report["results"]
        .as_array()
        .unwrap()
        .iter()
        .find(|result| result["target"] == "/a/")
        .unwrap()["measured_again"];
    assert_eq!(again["because"], serde_json::json!(["performance"]));
    assert_eq!(again["measurements"][0]["scores"]["performance"], 0.94);
    assert_eq!(again["measurements"][1]["scores"]["performance"], 1.0);
    assert_eq!(site.runs(), 3, "a page that passes is measured once");
    let next = site.step(&[]);
    assert_eq!((next.code, next.runs), (Some(0), 0), "{next:?}");
    assert_eq!(next.report["reused"], 2);
    assert_eq!(next.performance("/a/"), 0.97, "the median is kept");
}

#[test]
fn a_good_second_measurement_does_not_replace_a_bad_first_one() {
    let slow = ["performance=0.9", "performance=1", "performance=1"];
    let site = Site::new(&config(1, "performance = 0.96"), &[("/a/", &slow)]);
    let failure = "performance score 95 is below the budget 96";
    let first = site.step(&[]);
    assert_eq!((first.code, first.runs), (Some(1), 2), "{first:?}");
    assert_eq!(first.failures(), [failure]);
    let next = site.step(&[]);
    assert_eq!((next.code, next.runs), (Some(1), 0), "{next:?}");
    assert_eq!(next.failures(), [failure], "the same answer again");
    assert_eq!(next.report["reused"], 1);
}

#[test]
fn an_unchanged_page_that_fails_costs_one_measurement_or_none() {
    let slow = ["performance=0.9"];
    let site = Site::new(
        &config(3, "performance = 0.5"),
        &[("/a/", &slow), ("/steady/", &[])],
    );
    let strict = config(3, "performance = 0.95");
    let first = site.step(&[]);
    assert_eq!((first.code, first.runs), (Some(0), 6), "{first:?}");
    site.write("rasp.toml", &strict);
    let unconfirmed = site.step(&[]);
    assert_eq!(
        (unconfirmed.code, unconfirmed.runs),
        (Some(1), 3),
        "one measurement: {unconfirmed:?}"
    );
    assert!(
        unconfirmed
            .told
            .contains("/a/ [mobile] is measured again, because its saved result failed: "),
        "{unconfirmed:?}"
    );
    assert_eq!(unconfirmed.result("/a/")["runs"], 6);
    assert_eq!(unconfirmed.report["reused"], 1);
    for _ in 0..2 {
        let confirmed = site.step(&[]);
        assert_eq!((confirmed.code, confirmed.runs), (Some(1), 0), "none");
        assert_eq!(confirmed.report["reused"], 2);
    }
    let fresh = site.step(&["--no-cache"]);
    assert_eq!((fresh.code, fresh.runs), (Some(1), 9), "{fresh:?}");
    site.write("dist/a/index.html", &PAGE.replace("<title>x", "<title>y"));
    let changed = site.step(&[]);
    assert_eq!((changed.code, changed.runs), (Some(1), 6), "{changed:?}");
}

#[test]
fn a_run_without_the_cache_replaces_a_kept_failure() {
    let site = Site::new(
        &config(1, "performance = 0.95"),
        &[("/a/", &["performance=0.5"])],
    );
    assert_eq!(site.step(&[]).code, Some(1));
    site.script("/a/", &["performance=1"]);
    assert_eq!(site.step(&[]).code, Some(1), "kept");
    let fresh = site.step(&["--no-cache"]);
    assert_eq!((fresh.code, fresh.runs), (Some(0), 1), "{fresh:?}");
    assert_eq!(fresh.report["reused"], 0);
    let next = site.step(&[]);
    assert_eq!((next.code, next.runs), (Some(0), 0), "{next:?}");
}

#[test]
fn a_value_that_misses_two_limits_is_told_once() {
    let site = Site::new(
        &config(1, "performance = 0.5"),
        &[("/a/", &["performance=1"])],
    );
    assert_eq!(site.step(&["--update-baseline"]).code, Some(0));
    site.write("rasp.toml", &config(1, "performance = 0.9"));
    site.write("dist/a/index.html", &PAGE.replace("<title>x", "<title>y"));
    site.script("/a/", &["performance=0.8"]);
    let step = site.step(&[]);
    assert_eq!(
        step.failures()[..2],
        [
            "performance score 80 is below the budget 90",
            "performance score dropped from 100 to 80"
        ]
    );
    assert_eq!(
        step.result("/a/")["measured_again"]["because"],
        serde_json::json!(["performance"])
    );
}

#[test]
fn a_second_measurement_of_another_page_does_not_count() {
    let slow = ["performance=0.94", "login performance=1"];
    let site = Site::new(&config(1, "performance = 0.95"), &[("/a/", &slow)]);
    let step = site.step(&[]);
    assert_eq!((step.code, step.runs), (Some(1), 2), "{step:?}");
    assert_eq!(step.failures(), [BELOW]);
    assert!(
        step.told.contains("could not be measured again") && step.told.contains("/login/"),
        "{step:?}"
    );
    let next = site.step(&[]);
    assert_eq!((next.code, next.runs), (Some(1), 1), "{next:?}");
}

fn live_page() -> String {
    let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let url = format!("http://{}/a/", server.server_addr().to_ip().unwrap());
    drop(std::thread::spawn(move || {
        for request in server.incoming_requests() {
            drop(request.respond(tiny_http::Response::from_string(PAGE)));
        }
    }));
    url
}

#[test]
fn a_live_page_that_fails_is_measured_twice_in_every_run() {
    let url = live_page();
    let site = Site::new(&config(1, "performance = 0.95"), &[]);
    site.script("/a/", &["performance=0.94"]);
    for _ in 0..2 {
        let step = site.step(&[&url]);
        assert_eq!((step.code, step.runs), (Some(1), 2), "{step:?}");
        assert_eq!(step.failures(), [BELOW]);
    }
}

#[test]
fn a_run_stopped_before_the_second_measurement_only_misses_that_one() {
    let url = live_page();
    for (args, notes) in [(&[][..], 0), (&[url.as_str()][..], 1)] {
        let step = continued(args);
        assert_eq!((step.code, step.runs), (Some(0), 1), "{step:?}");
        assert_eq!(
            step.performance(step.report["results"][0]["target"].as_str().unwrap()),
            0.97
        );
        let told = step.report["notes"].as_array().unwrap();
        assert_eq!(told.len(), notes, "{step:?}");
        assert!(
            told.iter()
                .all(|note| note.as_str().unwrap().contains("interrupted"))
        );
    }
}

fn continued(args: &[&str]) -> Step {
    let slow = ["performance=0.94", "wait"];
    let site = Site::new(&config(1, "performance = 0.95"), &[("/a/", &slow)]);
    let mut all = vec!["audit", "web", "--chrome", "fake-chrome", "--no-static"];
    all.extend_from_slice(args);
    let mut child = site
        .command(&all)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    for _ in 0..600 {
        if site.runs() == 2 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    child.kill().unwrap();
    drop(child.wait());
    assert_eq!(site.runs(), 2);
    site.script("/a/", &["performance=1"]);
    site.step(args)
}

#[test]
fn the_median_is_taken_over_every_run() {
    let slow = [0.5, 0.6, 0.9, 0.7, 0.8, 1.0].map(|score| format!("performance={score}"));
    let slow: Vec<&str> = slow.iter().map(String::as_str).collect();
    let site = Site::new(&config(3, "performance = 0.75"), &[("/a/", &slow)]);
    let step = site.step(&[]);
    assert_eq!((step.code, step.runs), (Some(0), 6), "{step:?}");
    assert_eq!(step.performance("/a/"), 0.75);
    let again = &step.result("/a/")["measured_again"]["measurements"];
    assert_eq!(again[0]["scores"]["performance"], 0.6);
    assert_eq!(again[1]["scores"]["performance"], 0.8);
}

#[test]
fn a_baseline_keeps_the_median_and_not_the_better_measurement() {
    let slow = ["performance=0.94", "performance=1"];
    let site = Site::new(&config(1, "performance = 0.95"), &[("/a/", &slow)]);
    let step = site.step(&["--update-baseline"]);
    assert_eq!((step.code, step.runs), (Some(0), 2), "{step:?}");
    let baseline: Value = serde_json::from_str(&site.read(".rasp/audit/baseline.json")).unwrap();
    assert_eq!(
        baseline["entries"]["/a/ [mobile]"]["scores"]["performance"],
        0.97
    );
}

#[test]
fn a_regression_is_measured_again_and_then_known() {
    let site = Site::new(&config(1, ""), &[("/a/", &["performance=0.9"])]);
    assert_eq!(site.step(&["--update-baseline"]).code, Some(0));
    site.write("dist/a/index.html", &PAGE.replace("<title>x", "<title>y"));
    site.script("/a/", &["performance=0.5"]);
    let slower = site.step(&[]);
    assert_eq!((slower.code, slower.runs), (Some(1), 2), "{slower:?}");
    let dropped = "performance score dropped from 90 to 50";
    assert_eq!(slower.failures()[0], dropped);
    let next = site.step(&[]);
    assert_eq!((next.code, next.runs), (Some(1), 0), "{next:?}");
    assert_eq!(next.failures()[0], dropped);
    let accepted = site.step(&["--update-baseline"]);
    assert_eq!(accepted.runs, 0, "a new baseline measures nothing again");
    let after = site.step(&[]);
    assert_eq!((after.code, after.runs), (Some(0), 0), "{after:?}");
}

#[test]
fn a_failure_stays_when_the_page_cannot_be_measured_again() {
    let slow = ["performance=0.94", "die"];
    let site = Site::new(
        &config(1, "performance = 0.95"),
        &[("/a/", &slow), ("/steady/", &[])],
    );
    for (last, runs, reused) in [("first", 4, 0), ("saved", 2, 2)] {
        let step = site.step(&[]);
        assert_eq!((step.code, step.runs), (Some(1), runs), "{step:?}");
        assert_eq!(step.failures(), [BELOW]);
        assert_eq!(step.report["failed"], serde_json::json!([]));
        assert_eq!(step.report["results"].as_array().unwrap().len(), 2);
        assert_eq!(step.report["reused"], reused);
        assert!(
            step.told.contains(&format!(
                "/a/ [mobile] could not be measured again, so its {last} result counts: "
            )) && step.told.contains("Chrome went away"),
            "{step:?}"
        );
    }
    site.script("/a/", &["performance=1"]);
    let step = site.step(&[]);
    assert_eq!((step.code, step.runs), (Some(0), 1), "{step:?}");
    assert_eq!(step.performance("/a/"), 0.97, "the failure still counts");
}

#[test]
fn a_failure_is_not_cleared_or_confirmed_by_a_missing_value() {
    let slow = ["lcp=9000", "lcp=null network=none"];
    let site = Site::new(&config(1, "lcp = 2500"), &[("/a/", &slow)]);
    for runs in [2, 1] {
        let step = site.step(&[]);
        assert_eq!((step.code, step.runs), (Some(1), runs), "{step:?}");
        assert_eq!(step.failures(), ["LCP 9000 ms is over the budget 2500 ms"]);
        assert!(
            step.told.contains("could not be measured again")
                && step.told.contains("Lighthouse reported no LCP"),
            "{step:?}"
        );
    }
}

#[test]
fn a_page_that_never_gets_a_score_is_measured_twice_and_then_known() {
    let site = Site::new(
        &config(1, "performance = 0.95"),
        &[("/a/", &["performance=null"])],
    );
    for runs in [2, 0] {
        let step = site.step(&[]);
        assert_eq!((step.code, step.runs), (Some(1), runs), "{step:?}");
        assert_eq!(
            step.failures(),
            ["Lighthouse reported no performance score"]
        );
    }
    let shown = text(&site.audit(&[]).stdout);
    assert!(shown.contains("performance no value both times"), "{shown}");
}

#[test]
fn a_page_that_changes_while_it_is_measured_keeps_its_failure() {
    let external = "<script src=\"http://127.0.0.1:1/x.js\"></script>";
    for (steps, runs, more) in [
        (["performance=0.94 rebuild pause", "performance=1"], 1, ""),
        (["performance=0.94 redraw pause", "performance=1"], 1, ""),
        (["performance=0.94 remove pause", "performance=1"], 1, ""),
        (["performance=0.94", "performance=1 rebuild"], 2, ""),
        (["performance=0.94", "performance=1 rebuild"], 2, external),
        (["performance=0.94", "performance=1 redraw"], 2, ""),
        (["performance=0.94", "performance=1 swap"], 2, ""),
    ] {
        let site = Site::new(&config(1, "performance = 0.95"), &[("/a/", &steps)]);
        site.write("dist/a/index.html", &format!("{PAGE}{more}"));
        let step = site.step(&["--update-baseline"]);
        assert_eq!(
            (step.code, step.runs),
            (Some(1), runs),
            "{steps:?} {step:?}"
        );
        assert_eq!(step.failures(), [BELOW], "{steps:?}");
        assert!(
            step.told.contains(
                "could not be measured again, so its first result counts: its files changed while it was measured"
            ),
            "{steps:?} {step:?}"
        );
        assert!(site.read(".rasp/audit/baseline.json").contains("0.94"));
        site.write("dist/logo.png", "png");
        site.script("/a/", &["performance=1"]);
        let next = site.step(&[]);
        assert_eq!((next.code, next.runs), (Some(0), 1), "{steps:?} {next:?}");
    }
}

#[test]
fn a_second_measurement_does_not_change_what_does_not_depend_on_timing() {
    let budgets = "performance = 0.95\nseo = 0.95\nresources = { image = { size = 12 } }";
    let steps = [
        "performance=0.94 seo=0.9 size=20",
        "performance=1 seo=1 size=2",
    ];
    let site = Site::new(&config(1, budgets), &[("/a/", &steps)]);
    for runs in [2, 0] {
        let step = site.step(&[]);
        assert_eq!((step.code, step.runs), (Some(1), runs), "{step:?}");
        assert_eq!(step.performance("/a/"), 0.97);
        let failures = step.failures();
        assert_eq!(failures.len(), 2, "{failures:?}");
        assert_eq!(failures[0], "SEO score 90 is below the budget 95");
        assert!(failures[1].contains("image"), "{failures:?}");
    }
}

#[test]
fn a_shard_tells_the_merged_report_what_was_measured_again() {
    let slow = ["performance=0.94", "performance=1"];
    let site = Site::new(
        &config(1, "performance = 0.95"),
        &[("/a/", &slow), ("/steady/", &[])],
    );
    for shard in ["1/2", "2/2"] {
        let dir = format!("shards/{}", shard.replace('/', "-"));
        let output = site.audit(&["--shard", shard, "--report-dir", &dir]);
        assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    }
    let output = site.rasp(&["audit", "merge", "shards"]);
    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert!(
        text(&output.stdout).contains("performance 94, then 100, so 97 counts"),
        "{}",
        text(&output.stdout)
    );
}

#[test]
fn pages_of_overlapping_folders_keep_their_own_budgets() {
    let slow = ["performance=0.9", "performance=1"];
    let site = Site::new(
        "[audit.web]\nruns = 1\nform-factors = [\"mobile\"]\n[audit.web.page-budgets.\"/a/\"]\nperformance = 0.95\n",
        &[("/in/a/", &[]), ("/x/", &[])],
    );
    site.write("dist/in/logo.png", "png");
    site.script("/a/", &slow);
    let step = site.step(&["dist", "dist/in"]);
    let same: Vec<&Value> = step.report["results"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|result| result["target"] == "dist/in/a/")
        .collect();
    assert_eq!(same.len(), 2, "{step:?}");
    assert_eq!(
        same.iter()
            .filter(|result| result.get("measured_again").is_some())
            .count(),
        1,
        "{step:?}"
    );
    assert_eq!(step.code, Some(0), "{step:?}");
}
