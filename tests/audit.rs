use std::path::Path;
use std::process::{Command, Output};

use serde_json::Value;

fn rasp(dir: &Path, args: &[&str], env: &[(&str, &Path)]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_rasp"));
    _ = command
        .args(args)
        .current_dir(dir)
        .env_remove("GITHUB_ACTIONS")
        .env_remove("GITHUB_STEP_SUMMARY")
        .env("NO_COLOR", "1");
    for (key, value) in env {
        _ = command.env(key, value);
    }
    command.output().unwrap()
}

fn write(root: &Path, path: &str, text: &str) {
    let full = root.join(path);
    std::fs::create_dir_all(full.parent().unwrap()).unwrap();
    std::fs::write(full, text).unwrap();
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

const CLEAN: &str = "<!doctype html>\n<html lang=\"en\">\n<head>\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<title>Home</title>\n<link rel=\"stylesheet\" href=\"/style.css\">\n</head>\n<body><img src=\"/logo.png\" alt=\"logo\" width=\"10\" height=\"10\"></body>\n</html>\n";

fn site(root: &Path) {
    write(root, "dist/index.html", CLEAN);
    write(root, "dist/docs/index.html", CLEAN);
    write(root, "dist/style.css", "body{margin:0}");
    write(root, "dist/logo.png", "png");
}

fn project() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".git")).unwrap();
    dir
}

#[test]
fn static_only_passes_a_clean_build() {
    let dir = project();
    site(dir.path());
    let output = rasp(dir.path(), &["audit", "web", "dist", "--static-only"], &[]);
    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stdout));
    assert!(
        text(&output.stdout).contains("0 static error(s), 0 static warning(s)"),
        "{}",
        text(&output.stdout)
    );
}

#[test]
fn static_only_reports_broken_pages_with_lines() {
    let dir = project();
    site(dir.path());
    write(
        dir.path(),
        "dist/broken.html",
        "<!doctype html>\n<html>\n<head>\n<script src=\"/app.js\"></script>\n</head>\n<body>\n<img src=\"/hero.png\">\n</body>\n</html>\n",
    );
    write(dir.path(), "dist/hero.png", &"x".repeat(300 * 1024));
    let output = rasp(
        dir.path(),
        &["audit", "web", "dist", "--static-only", "--format", "json"],
        &[],
    );
    assert_eq!(output.status.code(), Some(1), "{}", text(&output.stderr));
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["passed"], false, "{report}");
    let found: Vec<(String, String, u64)> = report["static"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| {
            (
                d["rule"].as_str().unwrap().to_owned(),
                d["path"].as_str().unwrap().to_owned(),
                d["line"].as_u64().unwrap(),
            )
        })
        .collect();
    for expected in [
        ("html-lang", "dist/broken.html", 2),
        ("document-title", "dist/broken.html", 3),
        ("meta-viewport", "dist/broken.html", 3),
        ("render-blocking-script", "dist/broken.html", 4),
        ("image-alt", "dist/broken.html", 7),
        ("image-dimensions", "dist/broken.html", 7),
        ("large-asset", "dist/hero.png", 1),
    ] {
        let expected = (expected.0.to_owned(), expected.1.to_owned(), expected.2);
        assert!(found.contains(&expected), "{expected:?} in {found:?}");
    }
}

#[cfg(unix)]
#[test]
fn a_link_to_nowhere_in_the_folder_is_skipped() {
    let dir = project();
    site(dir.path());
    std::os::unix::fs::symlink("/no/such/file.js", dir.path().join("dist/app.js")).unwrap();
    let output = rasp(dir.path(), &["audit", "web", "dist", "--static-only"], &[]);
    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
}

#[test]
fn static_rules_follow_config() {
    let dir = project();
    site(dir.path());
    write(
        dir.path(),
        "dist/extra.html",
        "<!doctype html><html lang=en><head><meta name=viewport content=\"width=device-width\"><title>x</title></head><body><img src=a.png alt=a></body></html>",
    );
    write(
        dir.path(),
        "rasp.toml",
        "[audit.web]\ndir = \"dist\"\n[audit.web.static.rules]\nimage-dimensions = \"error\"\n",
    );
    let output = rasp(dir.path(), &["audit", "web", "--static-only"], &[]);
    assert_eq!(output.status.code(), Some(1), "{}", text(&output.stdout));
    assert!(
        text(&output.stdout).contains("image-dimensions"),
        "{}",
        text(&output.stdout)
    );
}

#[test]
fn nothing_to_audit_explains_the_fix() {
    let dir = project();
    let output = rasp(dir.path(), &["audit", "web"], &[]);
    assert_eq!(output.status.code(), Some(2), "exit");
    assert!(
        text(&output.stderr).contains("[audit.web]"),
        "{}",
        text(&output.stderr)
    );
}

#[test]
fn contradicting_flags_and_other_schemes_are_refused() {
    let dir = project();
    site(dir.path());
    let output = rasp(
        dir.path(),
        &["audit", "web", "dist", "--static-only", "--no-static"],
        &[],
    );
    assert_eq!(output.status.code(), Some(2), "{}", text(&output.stdout));
    assert!(
        text(&output.stderr).contains("cannot be used with"),
        "{}",
        text(&output.stderr)
    );
    let output = rasp(dir.path(), &["audit", "web", "ftp://example.com"], &[]);
    assert_eq!(output.status.code(), Some(2), "exit");
    assert!(
        text(&output.stderr).contains("ftp://example.com is not an http(s) URL"),
        "{}",
        text(&output.stderr)
    );
}

#[test]
fn a_named_baseline_that_does_not_exist_is_an_error() {
    let dir = project();
    site(dir.path());
    write(dir.path(), "rasp.toml", "[audit.web]\ndir = \"dist\"\n");
    let flag = rasp(
        dir.path(),
        &["audit", "web", "--no-static", "--baseline", "missing.json"],
        &[],
    );
    assert_eq!(flag.status.code(), Some(2), "{}", text(&flag.stdout));
    assert_eq!(
        text(&flag.stderr).trim_end(),
        "rasp: baseline missing.json does not exist; run with --update-baseline to create it"
    );
    write(
        dir.path(),
        "rasp.toml",
        "[audit.web]\ndir = \"dist\"\nbaseline = \"gate/base.json\"\n",
    );
    let config = rasp(dir.path(), &["audit", "web", "--no-static"], &[]);
    assert_eq!(config.status.code(), Some(2), "{}", text(&config.stdout));
    assert!(
        text(&config.stderr).contains(
            "rasp: baseline gate/base.json does not exist; run with --update-baseline to create it"
        ),
        "{}",
        text(&config.stderr)
    );
    let static_only = rasp(dir.path(), &["audit", "web", "--static-only"], &[]);
    assert_eq!(
        static_only.status.code(),
        Some(0),
        "{}",
        text(&static_only.stderr)
    );
}

#[test]
#[ignore = "needs Node.js and Chrome, and downloads Lighthouse; run with --ignored"]
fn real_lighthouse_on_a_served_directory() {
    let dir = project();
    site(dir.path());
    let output = rasp(
        dir.path(),
        &["audit", "web", "dist", "--runs", "1", "--format", "json"],
        &[],
    );
    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let results = report["results"].as_array().unwrap();
    let mut audited: Vec<(&str, &str)> = results
        .iter()
        .map(|result| {
            (
                result["target"].as_str().unwrap(),
                result["form_factor"].as_str().unwrap(),
            )
        })
        .collect();
    audited.sort_unstable();
    assert_eq!(
        audited,
        [
            ("/", "desktop"),
            ("/", "mobile"),
            ("/docs/", "desktop"),
            ("/docs/", "mobile")
        ],
        "{report}"
    );
    for result in results {
        let performance = result["median"]["scores"]["performance"].as_f64().unwrap();
        assert!(performance > 0.5, "{result}");
        assert!(
            result["median"]["metrics"]["lcp"].as_f64().unwrap() > 0.0,
            "{result}"
        );
    }
    assert!(
        report["lighthouse"].as_str().unwrap().contains("13.9.0"),
        "{report}"
    );
}

#[cfg(unix)]
mod lighthouse {
    use std::os::unix::fs::PermissionsExt as _;
    use std::path::{Path, PathBuf};

    use serde_json::Value;

    use super::{project, rasp, site, text, write};

    const FAKE: &str = r#"#!/bin/sh
. "$0.env"
chrome_ok=no
[ -f "$1" ] && chrome_ok=yes
while IFS= read -r line; do
url=$(printf '%s' "$line" | sed 's/.*"url":"\([^"]*\)".*/\1/')
ff=mobile
score="${FAKE_SCORE:-0.95}"
case "$line" in *'"desktop":true'*) ff=desktop; score=0.99 ;; esac
echo "$url $ff $chrome_ok" >> "$FAKE_LOG"
lcp="${FAKE_LCP:-1200}"
tr -d '\n' <<JSON
{"report":{"lighthouseVersion":"13.9.0","finalDisplayedUrl":"$url","categories":{"performance":{"score":$score},"accessibility":{"score":1},"best-practices":{"score":1},"seo":{"score":0.9}},
"audits":{"largest-contentful-paint":{"numericValue":$lcp},"cumulative-layout-shift":{"numericValue":0.01},"total-blocking-time":{"numericValue":20},
"network-requests":{"details":{"items":[{"url":"$url","resourceType":"Document","transferSize":2048},{"url":"http://localhost:9/x.js","resourceType":"Script","transferSize":40960}]}}}}}
JSON
echo
done
"#;

    struct Setup {
        dir: tempfile::TempDir,
        fake: PathBuf,
        log: PathBuf,
    }

    fn setup(config: &str) -> Setup {
        let dir = project();
        site(dir.path());
        write(dir.path(), "rasp.toml", config);
        let fake = dir.path().join("fake-lighthouse");
        std::fs::write(&fake, FAKE).unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(dir.path().join("fake-chrome"), "").unwrap();
        let log = dir.path().join("lighthouse.log");
        Setup { dir, fake, log }
    }

    fn tell(setup: &Setup, values: &[(&str, &Path)]) {
        let lines: Vec<String> = std::iter::once(&("FAKE_LOG", setup.log.as_path()))
            .chain(values)
            .map(|(name, value)| format!("{name}='{}'\n", value.display()))
            .collect();
        std::fs::write(setup.dir.path().join("fake-lighthouse.env"), lines.concat()).unwrap();
    }

    fn audit(setup: &Setup, args: &[&str], extra: &[(&str, &Path)]) -> std::process::Output {
        let mut all = vec!["audit", "web", "--chrome", "fake-chrome"];
        all.extend_from_slice(args);
        let (fake, more): (Vec<_>, Vec<_>) = extra
            .iter()
            .copied()
            .partition(|(name, _)| name.starts_with("FAKE_"));
        tell(setup, &fake);
        let mut env = vec![("RASP_LIGHTHOUSE", setup.fake.as_path())];
        env.extend(more);
        rasp(setup.dir.path(), &all, &env)
    }

    #[test]
    fn page_and_form_factor_flags_override_the_configured_pages() {
        let setup = setup("[audit.web]\ndir = \"dist\"\npages = [\"/\", \"/docs/\"]\nruns = 1\n");
        let output = audit(
            &setup,
            &[
                "--format",
                "json",
                "--page",
                "/docs/",
                "--form-factor",
                "desktop",
            ],
            &[],
        );
        assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        let results = report["results"].as_array().unwrap();
        assert_eq!(results.len(), 1, "{report}");
        assert_eq!(results[0]["target"], "/docs/", "{report}");
        assert_eq!(results[0]["form_factor"], "desktop", "{report}");
        let log = std::fs::read_to_string(&setup.log).unwrap();
        assert_eq!(log.lines().count(), 1, "{log}");
        assert!(log.trim_end().ends_with("/docs/ desktop yes"), "{log}");
    }

    #[test]
    fn served_pages_run_per_form_factor_with_medians_and_reports() {
        let setup = setup(
            "[audit.web]\ndir = \"dist\"\npages = [\"/\", \"/docs/\"]\nruns = 3\n[audit.web.budgets]\nperformance = 0.9\nlcp = 2500\n[audit.web.budgets.resources]\nthird-party = { count = 1 }\n",
        );
        let summary = setup.dir.path().join("summary.md");
        let output = audit(
            &setup,
            &["--format", "json", "--report-dir", "out"],
            &[("GITHUB_STEP_SUMMARY", summary.as_path())],
        );
        assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        let results = report["results"].as_array().unwrap();
        assert_eq!(results.len(), 4, "{report}");
        let order: Vec<(&str, &str)> = results
            .iter()
            .map(|result| {
                (
                    result["target"].as_str().unwrap(),
                    result["form_factor"].as_str().unwrap(),
                )
            })
            .collect();
        assert_eq!(
            order,
            [
                ("/", "mobile"),
                ("/docs/", "mobile"),
                ("/", "desktop"),
                ("/docs/", "desktop")
            ],
            "worst first"
        );
        assert_eq!(results[0]["median"]["scores"]["performance"], 0.95, "score");
        assert_eq!(
            results[2]["median"]["scores"]["performance"], 0.99,
            "desktop"
        );
        assert_eq!(
            results[0]["median"]["resources"]["third-party"]["size"], 40960.0,
            "3p"
        );
        let log = std::fs::read_to_string(&setup.log).unwrap();
        assert_eq!(log.lines().count(), 12, "{log}");
        assert!(
            log.lines()
                .all(|line| line.starts_with("http://127.0.0.1:") && line.ends_with(" yes")),
            "{log}"
        );
        assert!(log.contains("/docs/ desktop"), "{log}");
        for file in ["report.json", "report.md", "report.html"] {
            assert!(setup.dir.path().join("out").join(file).is_file(), "{file}");
        }
        let summary = std::fs::read_to_string(summary).unwrap();
        assert!(
            summary.starts_with("## rasp audit web: passed"),
            "{summary}"
        );
        assert!(summary.contains("| `/docs/` | desktop | 99 |"), "{summary}");
    }

    #[test]
    fn budgets_fail_with_github_annotations() {
        let setup = setup(
            "[audit.web]\ndir = \"dist\"\nruns = 1\nform-factors = [\"mobile\"]\n[audit.web.budgets]\nperformance = 0.97\ninp = 200\n[audit.web.budgets.resources]\nscript = { size = \"20 KB\" }\n",
        );
        let output = audit(&setup, &["--format", "github"], &[]);
        assert_eq!(output.status.code(), Some(1), "{}", text(&output.stderr));
        let stdout = text(&output.stdout);
        assert!(
            stdout.contains("::error title=rasp audit performance::/ [mobile] performance score 95 is below the budget 97"),
            "{stdout}"
        );
        assert!(
            stdout.contains("::error title=rasp audit script.size::"),
            "{stdout}"
        );
        assert!(
            stdout.contains("::warning title=rasp audit inp::"),
            "{stdout}"
        );
    }

    #[test]
    fn baseline_then_regression() {
        let setup = setup(
            "[audit.web]\ndir = \"dist\"\npages = [\"/\"]\nruns = 1\nform-factors = [\"mobile\"]\n",
        );
        let output = audit(&setup, &["--update-baseline"], &[]);
        assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
        let baseline = setup.dir.path().join(".rasp/audit/baseline.json");
        let saved: Value =
            serde_json::from_str(&std::fs::read_to_string(&baseline).unwrap()).unwrap();
        assert_eq!(
            saved["entries"]["/ [mobile]"]["metrics"]["lcp"], 1200.0,
            "{saved}"
        );
        let output = audit(
            &setup,
            &["--format", "json", "--no-cache"],
            &[
                ("FAKE_SCORE", Path::new("0.80")),
                ("FAKE_LCP", Path::new("1800")),
            ],
        );
        assert_eq!(output.status.code(), Some(1), "{}", text(&output.stderr));
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        let kinds: Vec<(&str, &str)> = report["findings"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| (f["kind"].as_str().unwrap(), f["key"].as_str().unwrap()))
            .collect();
        assert_eq!(
            kinds,
            vec![("regression", "performance"), ("regression", "lcp")],
            "{report}"
        );
        assert_eq!(report["baseline"], ".rasp/audit/baseline.json", "{report}");
    }

    #[test]
    fn a_baseline_at_a_custom_path_gates_later_runs() {
        let setup = setup("[audit.web]\ndir = \"dist\"\nruns = 1\nform-factors = [\"mobile\"]\n");
        let saved = audit(
            &setup,
            &["--update-baseline", "--baseline", "gate/base.json"],
            &[],
        );
        assert_eq!(saved.status.code(), Some(0), "{}", text(&saved.stderr));
        assert!(setup.dir.path().join("gate/base.json").is_file());
        assert!(!setup.dir.path().join(".rasp/audit/baseline.json").exists());
        let slower = [("FAKE_SCORE", Path::new("0.80"))];
        let gated = audit(
            &setup,
            &["--baseline", "gate/base.json", "--no-cache"],
            &slower,
        );
        assert_eq!(gated.status.code(), Some(1), "{}", text(&gated.stderr));
        assert!(
            text(&gated.stdout).contains("performance score dropped from 95 to 80"),
            "{}",
            text(&gated.stdout)
        );
        let ungated = audit(&setup, &["--no-cache"], &slower);
        assert_eq!(ungated.status.code(), Some(0), "{}", text(&ungated.stdout));
        let created = audit(
            &setup,
            &["--update-baseline", "--baseline", "fresh/base.json"],
            &[],
        );
        assert_eq!(created.status.code(), Some(0), "{}", text(&created.stderr));
        assert!(setup.dir.path().join("fresh/base.json").is_file());
    }

    #[test]
    fn pipeline_audit_step_runs_and_fails_the_pipeline() {
        let setup = setup(
            "[audit.web]\ndir = \"dist\"\nruns = 1\nform-factors = [\"desktop\"]\nchrome = \"fake-chrome\"\n[audit.web.budgets]\nseo = 0.95\n[pipelines.site]\ntasks = [\"audit\"]\n",
        );
        tell(&setup, &[]);
        let output = rasp(
            setup.dir.path(),
            &["run", "site", "--no-cache"],
            &[("RASP_LIGHTHOUSE", setup.fake.as_path())],
        );
        let stdout = text(&output.stdout);
        assert_eq!(
            output.status.code(),
            Some(1),
            "{stdout}{}",
            text(&output.stderr)
        );
        assert!(
            stdout.contains("SEO score 90 is below the budget 95"),
            "{stdout}"
        );
        assert!(
            std::fs::read_to_string(&setup.log)
                .unwrap()
                .contains(" desktop yes"),
            "ran"
        );
    }
}
