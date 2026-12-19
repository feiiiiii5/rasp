use std::path::Path;
use std::process::{Command, Output};

use serde_json::Value;

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn rasp_env(dir: &Path, args: &[&str], env: &[(&str, &str)]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_rasp"));
    let _ = command
        .args(args)
        .current_dir(dir)
        .env("NO_COLOR", "1")
        .env_remove("GITHUB_ACTIONS")
        .env_remove("GITHUB_STEP_SUMMARY")
        .env_remove("RASP_CACHE_DIR");
    for (key, value) in env {
        let _ = command.env(key, value);
    }
    command.output().unwrap()
}

fn rasp(dir: &Path, args: &[&str]) -> Output {
    rasp_env(dir, args, &[])
}

fn ok(dir: &Path, args: &[&str]) -> String {
    let out = rasp(dir, args);
    assert_eq!(
        out.status.code(),
        Some(0),
        "rasp {args:?}: {}{}",
        text(&out.stdout),
        text(&out.stderr)
    );
    text(&out.stdout)
}

fn write(dir: &Path, path: &str, content: &str) {
    let path = dir.join(path);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, content).unwrap();
}

fn read(dir: &Path, path: &str) -> String {
    std::fs::read_to_string(dir.join(path)).unwrap()
}

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {}", text(&out.stderr));
}

fn repo() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for args in [
        vec!["init", "-q", "-b", "main"],
        vec!["config", "user.email", "dev@example.com"],
        vec!["config", "user.name", "Dev"],
        vec!["config", "commit.gpgsign", "false"],
        vec!["config", "core.autocrlf", "false"],
    ] {
        git(dir.path(), &args);
    }
    dir
}

fn line_for<'a>(stdout: &'a str, id: &str) -> &'a str {
    stdout
        .lines()
        .find(|line| line.split_whitespace().nth(1) == Some(id))
        .unwrap_or_else(|| panic!("no line for {id} in:\n{stdout}"))
}

const CHAIN: &str = r#"
[tasks.gen]
run = "mkdir -p gen && cp src/input.txt gen/out.txt"
inputs = ["src/**"]
outputs = ["gen/**"]

[tasks.build]
run = "cat gen/out.txt > built.txt && echo built"
deps = ["gen"]
inputs = ["gen/**"]
outputs = ["built.txt"]

[tasks.lint-src]
run = "echo linting"
inputs = ["docs/**"]

[pipelines.all]
description = "build everything"
tasks = ["build", "lint-src"]
parallel = 2
"#;

#[test]
fn runs_dependencies_first_and_caches_by_content() {
    let dir = repo();
    let root = dir.path();
    write(root, "rasp.toml", CHAIN);
    write(root, "src/input.txt", "one\n");
    let first = ok(root, &["run", "all"]);
    assert!(line_for(&first, "gen").starts_with('✓'), "{first}");
    assert!(!line_for(&first, "build").contains("cached"), "{first}");
    assert!(first.contains("built"), "task output is shown: {first}");
    let gen_at = first.find("✓ gen").unwrap();
    let build_at = first.find("✓ build").unwrap();
    assert!(gen_at < build_at, "dependency runs first: {first}");
    assert_eq!(read(root, "built.txt"), "one\n", "build used gen output");
    assert!(
        root.join(".rasp/cache/.gitignore").is_file(),
        "cache ignores itself"
    );

    let second = ok(root, &["run", "all"]);
    for id in ["gen", "build", "lint-src"] {
        assert!(
            line_for(&second, id).contains("cached"),
            "{id} cached: {second}"
        );
    }
    assert!(second.contains("3 passed (3 cached)"), "{second}");

    std::fs::remove_dir_all(root.join("gen")).unwrap();
    std::fs::remove_file(root.join("built.txt")).unwrap();
    let restored = ok(root, &["run", "all"]);
    assert!(line_for(&restored, "gen").contains("cached"), "{restored}");
    assert_eq!(
        read(root, "gen/out.txt"),
        "one\n",
        "outputs restored from cache"
    );
    assert_eq!(
        read(root, "built.txt"),
        "one\n",
        "outputs restored from cache"
    );

    write(root, "src/input.txt", "two\n");
    let changed = ok(root, &["run", "all"]);
    assert!(!line_for(&changed, "gen").contains("cached"), "{changed}");
    assert!(!line_for(&changed, "build").contains("cached"), "{changed}");
    assert!(
        line_for(&changed, "lint-src").contains("cached"),
        "{changed}"
    );
    assert_eq!(read(root, "built.txt"), "two\n", "rebuilt");

    let forced = ok(root, &["run", "all", "--force"]);
    assert!(forced.contains("0 cached"), "{forced}");
    let uncached = ok(root, &["run", "build", "--no-cache"]);
    assert!(uncached.contains("(0 cached)"), "{uncached}");

    let cleaned = ok(root, &["cache", "clean"]);
    assert!(cleaned.starts_with("removed"), "{cleaned}");
    assert!(!root.join(".rasp/cache").exists(), "cache removed");
}

#[cfg(unix)]
#[test]
fn symlinked_inputs_hash_by_their_target() {
    let dir = repo();
    let root = dir.path();
    write(
        root,
        "rasp.toml",
        "[tasks.list]\nrun = \"echo listed\"\ninputs = [\"src/**\"]\n",
    );
    write(root, "pkg/brew/rasp.rb", "class Rasp; end\n");
    write(root, "pkg/scoop/rasp.json", "{}\n");
    write(root, "src/main.txt", "main\n");
    std::os::unix::fs::symlink("../pkg/brew", root.join("src/Formula")).unwrap();
    std::os::unix::fs::symlink("missing.txt", root.join("src/dangling")).unwrap();
    write(root, "shared/config.json", "{\"level\": 1}\n");
    std::os::unix::fs::symlink("../shared/config.json", root.join("src/config.json")).unwrap();
    let first = ok(root, &["run", "list"]);
    assert!(!line_for(&first, "list").contains("cached"), "{first}");
    let second = ok(root, &["run", "list"]);
    assert!(line_for(&second, "list").contains("cached"), "{second}");
    write(root, "shared/config.json", "{\"level\": 2}\n");
    let edited = ok(root, &["run", "list"]);
    assert!(!line_for(&edited, "list").contains("cached"), "{edited}");
    let again = ok(root, &["run", "list"]);
    assert!(line_for(&again, "list").contains("cached"), "{again}");
    std::fs::remove_file(root.join("src/Formula")).unwrap();
    std::os::unix::fs::symlink("../pkg/scoop", root.join("src/Formula")).unwrap();
    let retargeted = ok(root, &["run", "list"]);
    assert!(
        !line_for(&retargeted, "list").contains("cached"),
        "{retargeted}"
    );
}

#[test]
fn plan_prints_the_graph_and_cache_state() {
    let dir = repo();
    let root = dir.path();
    write(root, "rasp.toml", CHAIN);
    write(root, "src/input.txt", "one\n");
    let plan: Value = serde_json::from_str(&ok(root, &["plan", "all", "--json"])).unwrap();
    assert_eq!(plan["kind"], "pipeline", "{plan}");
    assert_eq!(plan["parallel"], 2, "{plan}");
    assert_eq!(plan["levels"], 2, "{plan}");
    let nodes = plan["nodes"].as_array().unwrap();
    let find = |id: &str| nodes.iter().find(|n| n["id"] == id).unwrap().clone();
    assert_eq!(find("build")["deps"], serde_json::json!(["gen"]), "{plan}");
    assert_eq!(find("build")["level"], 2, "{plan}");
    assert_eq!(find("gen")["status"], "run", "{plan}");
    drop(ok(root, &["run", "all"]));
    let plan: Value = serde_json::from_str(&ok(root, &["plan", "all", "--json"])).unwrap();
    assert!(
        plan["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .all(|n| n["status"] == "cached"),
        "{plan}"
    );
    let text_plan = ok(root, &["plan", "all"]);
    assert!(text_plan.contains("pipeline all"), "{text_plan}");
    assert!(text_plan.contains("level 2"), "{text_plan}");
    assert!(text_plan.contains("<- gen"), "{text_plan}");
}

#[test]
fn failures_skip_dependents_and_fail_fast_stops_the_rest() {
    let dir = repo();
    let root = dir.path();
    write(
        root,
        "rasp.toml",
        r#"
[tasks.broken]
run = "echo boom && exit 3"

[tasks.after]
run = "echo after"
deps = ["broken"]

[tasks.other]
run = "echo other"
deps = ["slow"]

[tasks.slow]
run = "echo slow"

[pipelines.keep-going]
tasks = ["after", "other"]
fail_fast = false
parallel = 1

[pipelines.stop]
tasks = ["after", "other"]
parallel = 1
"#,
    );
    let out = rasp(root, &["run", "keep-going"]);
    assert_eq!(out.status.code(), Some(1), "fails");
    let stdout = text(&out.stdout);
    assert!(line_for(&stdout, "broken").contains("exit 3"), "{stdout}");
    assert!(stdout.contains("boom"), "{stdout}");
    assert!(
        line_for(&stdout, "after").contains("broken did not pass"),
        "{stdout}"
    );
    assert!(
        line_for(&stdout, "other").starts_with('✓'),
        "independent task still ran: {stdout}"
    );
    assert!(stdout.contains("1 failed, 1 skipped"), "{stdout}");

    let out = rasp(root, &["run", "stop"]);
    assert_eq!(out.status.code(), Some(1), "fails");
    let stdout = text(&out.stdout);
    let skipped = stdout.lines().filter(|l| l.contains("skipped")).count();
    assert!(
        skipped >= 2,
        "fail fast skips the remaining tasks: {stdout}"
    );
    let out = rasp(root, &["run", "stop", "--no-fail-fast"]);
    assert!(
        line_for(&text(&out.stdout), "other").starts_with('✓'),
        "flag overrides"
    );
}

#[test]
fn rejects_cycles_unknown_targets_and_bad_definitions() {
    let dir = repo();
    let root = dir.path();
    write(
        root,
        "rasp.toml",
        "[tasks.a]\nrun = \"true\"\ndeps = [\"b\"]\n[tasks.b]\nrun = \"true\"\ndeps = [\"a\"]\n",
    );
    let out = rasp(root, &["run", "a"]);
    assert_eq!(out.status.code(), Some(2), "cycle is an error");
    assert!(text(&out.stderr).contains("cycle"), "{}", text(&out.stderr));
    let out = rasp(root, &["run", "nope"]);
    assert!(
        text(&out.stderr).contains("no task or pipeline named `nope`"),
        "{}",
        text(&out.stderr)
    );
    write(
        root,
        "rasp.toml",
        "[tasks.a]\nrun = \"true\"\nstep = \"check\"\n",
    );
    let out = rasp(root, &["run", "a"]);
    assert!(
        text(&out.stderr).contains("both `run` and `step`"),
        "{}",
        text(&out.stderr)
    );
}

#[test]
fn config_given_as_a_bare_file_name_runs_from_the_current_directory() {
    let dir = repo();
    let root = dir.path();
    write(
        root,
        "rasp2.toml",
        "[tasks.hello]\nrun = \"echo hi > out.txt\"\n",
    );
    drop(ok(
        root,
        &["run", "hello", "--config", "rasp2.toml", "--no-cache"],
    ));
    assert_eq!(read(root, "out.txt"), "hi\n");
}

#[test]
fn builtin_steps_feed_ci_reports_and_github_annotations() {
    let dir = repo();
    let root = dir.path();
    write(
        root,
        "rasp.toml",
        "[rules]\ntrailing-whitespace = \"error\"\n\n[pipelines.gate]\ntasks = [\"check\", \"loc\"]\n",
    );
    write(root, "src/app.py", "x = 1   \n");
    write(root, "README.md", "# demo\n");
    let summary = root.join("summary.md");
    let out = rasp_env(
        root,
        &[
            "run",
            "gate",
            "--report",
            "junit=out/rasp.xml",
            "--report",
            "sarif=out/rasp.sarif",
            "--report",
            "gitlab=out/gl.json",
            "--report",
            "json=out/run.json",
            "--report",
            "markdown=out/summary.md",
        ],
        &[
            ("GITHUB_ACTIONS", "true"),
            ("GITHUB_STEP_SUMMARY", summary.to_str().unwrap()),
        ],
    );
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stdout));
    let stdout = text(&out.stdout);
    assert!(stdout.contains("::group::check failed"), "{stdout}");
    assert!(
        stdout.contains("::error file=src/app.py,line=1"),
        "diagnostic annotation: {stdout}"
    );
    assert!(stdout.contains("title=rasp task check failed"), "{stdout}");
    let junit = read(root, "out/rasp.xml");
    assert!(
        junit.contains(r#"<testcase classname="gate" name="check""#),
        "{junit}"
    );
    assert!(junit.contains("<failure"), "{junit}");
    assert!(junit.contains("src/app.py:1:"), "{junit}");
    let sarif: Value = serde_json::from_str(&read(root, "out/rasp.sarif")).unwrap();
    assert_eq!(
        sarif["runs"][0]["results"][0]["locations"][0]["physicalLocation"]["artifactLocation"]["uri"],
        "src/app.py"
    );
    let gitlab: Value = serde_json::from_str(&read(root, "out/gl.json")).unwrap();
    assert_eq!(gitlab[0]["location"]["path"], "src/app.py", "{gitlab}");
    assert_eq!(gitlab[0]["severity"], "major", "{gitlab}");
    assert_eq!(
        gitlab[0]["fingerprint"].as_str().unwrap().len(),
        64,
        "{gitlab}"
    );
    let run: Value = serde_json::from_str(&read(root, "out/run.json")).unwrap();
    assert_eq!(run["passed"], false, "{run}");
    let step_summary = std::fs::read_to_string(&summary).unwrap();
    assert!(
        step_summary.contains("| `check` | **failed** |"),
        "{step_summary}"
    );
    assert_eq!(step_summary, read(root, "out/summary.md"), "same markdown");
    assert!(
        step_summary.ends_with('\n') && !step_summary.ends_with("\n\n"),
        "one final newline: {step_summary:?}"
    );

    write(root, "src/app.py", "x = 1\n");
    let passed = ok(root, &["run", "gate"]);
    assert!(passed.contains("2 passed"), "{passed}");
    let again = ok(root, &["run", "check"]);
    assert!(
        line_for(&again, "check").contains("cached"),
        "builtin steps cache: {again}"
    );
}

#[test]
fn default_ci_pipeline_runs_check_fmt_and_lint() {
    let dir = repo();
    let root = dir.path();
    write(root, "src/app.py", "x = 1\n");
    write(root, "web/app.js", "const a = 1;\nexport { a };\n");
    let plan: Value = serde_json::from_str(&ok(root, &["plan", "--json"])).unwrap();
    let ids: Vec<&str> = plan["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["check", "fmt", "lint"], "{plan}");
    let run = ok(root, &["run"]);
    assert!(run.contains("pipeline ci: 3 passed"), "{run}");
    write(root, "src/app.py", "x  =  1\nimport os\n");
    let out = rasp(root, &["run", "--report", "gitlab=gl.json"]);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stdout));
    let stdout = text(&out.stdout);
    assert!(line_for(&stdout, "fmt").contains("failed"), "{stdout}");
    assert!(line_for(&stdout, "lint").contains("failed"), "{stdout}");
    let gitlab: Value = serde_json::from_str(&read(root, "gl.json")).unwrap();
    let rules: Vec<&str> = gitlab
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["check_name"].as_str().unwrap())
        .collect();
    assert!(rules.contains(&"fmt"), "{gitlab}");
    assert!(rules.iter().any(|r| r.starts_with("ruff/")), "{gitlab}");
    write(root, "src/app.py", "x = 1\n");
    write(root, "web/app.js", "debugger;\n");
    let out = rasp(root, &["run", "lint", "--report", "gitlab=gl.json"]);
    let gitlab: Value = serde_json::from_str(&read(root, "gl.json")).unwrap();
    assert!(
        gitlab.as_array().unwrap().iter().any(|d| d["check_name"]
            .as_str()
            .unwrap()
            .starts_with("oxlint/")
            && d["location"]["path"] == "web/app.js"),
        "{gitlab} {}",
        text(&out.stdout)
    );
}

#[test]
fn ci_lint_reports_findings_from_ruff_oxlint_and_external_linters_together() {
    let dir = repo();
    let root = dir.path();
    write(
        root,
        "Cargo.toml",
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    write(
        root,
        "src/lib.rs",
        "pub fn size(text: &String) -> usize {\n    text.len()\n}\n",
    );
    write(root, "app.py", "import os\n");
    write(root, "web/app.js", "debugger;\n");
    let out = rasp(root, &["run", "lint", "--report", "gitlab=gl.json"]);
    let gitlab: Value = serde_json::from_str(&read(root, "gl.json")).unwrap();
    let found: Vec<(&str, &str)> = gitlab
        .as_array()
        .unwrap()
        .iter()
        .map(|d| {
            (
                d["check_name"].as_str().unwrap(),
                d["location"]["path"].as_str().unwrap(),
            )
        })
        .collect();
    let context = format!("{found:?} {}", text(&out.stdout));
    assert!(found.contains(&("ruff/F401", "app.py")), "{context}");
    assert!(
        found
            .iter()
            .any(|(rule, path)| rule.starts_with("oxlint/") && *path == "web/app.js"),
        "{context}"
    );
    let lint = rasp(root, &["lint", "--format", "json"]);
    let direct: Value = serde_json::Deserializer::from_slice(&lint.stdout)
        .into_iter::<Value>()
        .next()
        .unwrap()
        .unwrap();
    let direct_clippy = direct["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["rule"] == "clippy/ptr_arg" && d["path"] == "src/lib.rs")
        .count();
    assert!(direct_clippy > 0, "{direct}");
    assert_eq!(
        found
            .iter()
            .filter(|found| **found == ("clippy/ptr_arg", "src/lib.rs"))
            .count(),
        direct_clippy,
        "{context}"
    );
    assert!(
        found
            .iter()
            .all(|(rule, path)| *rule != "oxlint/oxlint" && !path.is_empty()),
        "{context}"
    );
}

#[test]
fn workspace_tasks_follow_the_package_graph_and_affected() {
    let dir = repo();
    let root = dir.path();
    write(root, "pnpm-workspace.yaml", "packages:\n  - packages/*\n");
    write(
        root,
        "package.json",
        "{\"name\":\"mono\",\"private\":true}\n",
    );
    write(root, "packages/core/package.json", "{\"name\":\"core\"}\n");
    write(root, "packages/core/index.js", "export const core = 1;\n");
    write(
        root,
        "packages/ui/package.json",
        "{\"name\":\"ui\",\"dependencies\":{\"core\":\"workspace:*\"}}\n",
    );
    write(root, "packages/ui/index.js", "export const ui = 1;\n");
    write(root, "packages/docs/package.json", "{\"name\":\"docs\"}\n");
    write(root, "packages/docs/index.js", "export const docs = 1;\n");
    write(
        root,
        "rasp.toml",
        r#"
[tasks.build]
run = "echo $RASP_PACKAGE > built.txt"
deps = ["^build"]
workspaces = true
inputs = ["index.js", "package.json"]
outputs = ["built.txt"]

[tasks.test]
run = "test -f built.txt"
deps = ["build"]
workspaces = ["ui", "core"]
"#,
    );
    git(root, &["add", "-A"]);
    git(root, &["commit", "-q", "-m", "base"]);
    let plan: Value = serde_json::from_str(&ok(root, &["plan", "test", "--json"])).unwrap();
    let nodes = plan["nodes"].as_array().unwrap();
    let ids: Vec<&str> = nodes.iter().map(|n| n["id"].as_str().unwrap()).collect();
    assert_eq!(ids.len(), 4, "{ids:?}");
    let ui_build = nodes.iter().find(|n| n["id"] == "build#ui").unwrap();
    assert_eq!(
        ui_build["deps"],
        serde_json::json!(["build#core"]),
        "{plan}"
    );
    assert_eq!(ui_build["dir"], "packages/ui", "{plan}");
    let run = ok(root, &["run", "test"]);
    assert!(run.contains("4 passed"), "{run}");
    assert_eq!(
        read(root, "packages/ui/built.txt").trim(),
        "ui",
        "package env"
    );

    write(root, "packages/core/index.js", "export const core = 2;\n");
    let plan: Value =
        serde_json::from_str(&ok(root, &["plan", "build", "--affected", "--json"])).unwrap();
    let mut ids: Vec<&str> = plan["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n["id"].as_str().unwrap())
        .collect();
    ids.sort_unstable();
    assert_eq!(
        ids,
        ["build#core", "build#ui"],
        "core changed, ui depends on it: {plan}"
    );
    assert_eq!(
        plan["affected"]["packages"],
        serde_json::json!(["core", "ui"]),
        "{plan}"
    );
    let run = ok(root, &["run", "build", "--affected"]);
    assert!(run.contains("2 passed"), "{run}");
    let single = ok(root, &["run", "build#docs"]);
    assert!(single.contains("1 passed"), "{single}");
}

#[test]
fn init_writes_a_github_workflow() {
    let dir = repo();
    let root = dir.path();
    let out = ok(root, &["init", "--ci", "github", "--pipeline", "gate"]);
    assert!(out.contains(".github/workflows/rasp.yml"), "{out}");
    let workflow = read(root, ".github/workflows/rasp.yml");
    let version = env!("CARGO_PKG_VERSION");
    assert!(
        workflow.contains(&format!("uses: pulkitxm/rasp@v{version}")),
        "{workflow}"
    );
    assert!(workflow.contains("pipeline: gate"), "{workflow}");
    assert!(workflow.contains("fetch-depth: 0"), "{workflow}");
    assert!(
        read(root, ".gitignore").contains(".rasp/cache/"),
        "gitignore"
    );
    let again = rasp(root, &["init", "--ci", "github"]);
    assert_eq!(again.status.code(), Some(2), "refuses to overwrite");
    drop(ok(
        root,
        &["init", "--ci", "github", "--reusable", "--force"],
    ));
    let workflow = read(root, ".github/workflows/rasp.yml");
    assert!(
        workflow.contains(&format!(
            "uses: pulkitxm/rasp/.github/workflows/rasp.yml@v{version}"
        )),
        "{workflow}"
    );
}

#[test]
fn check_writes_junit_and_gitlab_formats() {
    let dir = repo();
    let root = dir.path();
    write(root, "a.txt", "trailing   \n");
    let out = rasp(root, &["check", "--format", "junit"]);
    let junit = text(&out.stdout);
    assert!(junit.starts_with("<?xml"), "{junit}");
    assert!(junit.contains(r#"name="a.txt""#), "{junit}");
    let out = rasp(root, &["check", "--format", "gitlab"]);
    let gitlab: Value = serde_json::from_str(&text(&out.stdout)).unwrap();
    assert_eq!(gitlab[0]["check_name"], "trailing-whitespace", "{gitlab}");
    assert_eq!(gitlab[0]["severity"], "minor", "{gitlab}");
}

#[cfg(unix)]
#[test]
fn ci_lint_runs_each_linter_once() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = repo();
    let root = dir.path();
    write(
        root,
        "Cargo.toml",
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    write(
        root,
        "src/lib.rs",
        "pub fn size(text: &String) -> usize {\n    text.len()\n}\n",
    );
    write(root, "app.py", "import os\n");
    write(root, "web/app.js", "debugger;\n");
    write(root, ".gitignore", "/target\n/calls.log\n/cargo\n");
    let cargo = Command::new("sh")
        .args(["-c", "command -v cargo"])
        .output()
        .unwrap();
    let cargo = text(&cargo.stdout).trim().to_owned();
    let wrapper = root.join("cargo");
    std::fs::write(
        &wrapper,
        format!(
            "#!/bin/sh\necho \"$1\" >> \"{}\"\nexec \"{cargo}\" \"$@\"\n",
            root.join("calls.log").display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)).unwrap();
    let out = rasp_env(
        root,
        &["run", "lint", "--no-cache", "--report", "gitlab=gl.json"],
        &[("RASP_CARGO", wrapper.to_str().unwrap())],
    );
    let calls = read(root, "calls.log");
    assert_eq!(
        calls.lines().filter(|call| *call == "clippy").count(),
        1,
        "{calls} {}",
        text(&out.stdout)
    );
    let gitlab: Value = serde_json::from_str(&read(root, "gl.json")).unwrap();
    let rules: Vec<&str> = gitlab
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["check_name"].as_str().unwrap())
        .collect();
    assert!(rules.contains(&"ruff/F401"), "{gitlab}");
    assert!(rules.contains(&"clippy/ptr_arg"), "{gitlab}");
    assert!(
        rules.iter().any(|rule| rule.starts_with("oxlint/")),
        "{gitlab}"
    );
}
