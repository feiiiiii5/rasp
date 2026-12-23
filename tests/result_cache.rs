use std::path::Path;
use std::process::{Command, Output};

use serde_json::Value;

struct Project {
    dir: tempfile::TempDir,
    cache: tempfile::TempDir,
}

impl Project {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("rasp.toml"), "").unwrap();
        Self {
            dir,
            cache: tempfile::tempdir().unwrap(),
        }
    }

    fn path(&self) -> &Path {
        self.dir.path()
    }

    fn write(&self, rel: &str, text: &str) {
        std::fs::write(self.path().join(rel), text).unwrap();
    }

    fn rasp(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_rasp"))
            .args(args)
            .current_dir(self.path())
            .env("RASP_CACHE_DIR", self.cache.path())
            .env_remove("GITHUB_ACTIONS")
            .output()
            .unwrap()
    }

    fn json(&self, args: &[&str]) -> Value {
        let output = self.rasp(args);
        serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
            panic!(
                "{error}: {}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            )
        })
    }

    fn rules(&self, args: &[&str]) -> Vec<String> {
        let mut all = vec![args[0], "--format", "json"];
        all.extend(&args[1..]);
        let value = self.json(&all);
        let list = value
            .get("diagnostics")
            .and_then(Value::as_array)
            .cloned()
            .or_else(|| value.as_array().cloned())
            .unwrap_or_default();
        let mut rules: Vec<String> = list
            .iter()
            .filter_map(|d| d.get("rule").and_then(Value::as_str))
            .map(str::to_owned)
            .collect();
        rules.sort();
        rules
    }

    fn cached(&self, tool: &str) -> u64 {
        self.json(&["cache", "stats", "--json"])
            .pointer(&format!("/tools/{tool}/entries"))
            .and_then(Value::as_u64)
            .unwrap_or(0)
    }
}

const DASH: &str = "\u{2014}";

#[test]
fn check_results_are_cached_and_follow_content() {
    let project = Project::new();
    project.write("notes.txt", &format!("one {DASH} two\n"));
    project.write("clean.txt", "fine\n");
    assert_eq!(project.rules(&["check"]), ["no-em-dash"], "first run");
    assert!(project.cached("check") >= 2, "every file cached");
    assert_eq!(project.rules(&["check"]), ["no-em-dash"], "cached run");
    project.write("notes.txt", "one, two\n");
    assert!(project.rules(&["check"]).is_empty(), "edit seen");
    project.write("clean.txt", &format!("now {DASH} dirty\n"));
    assert_eq!(project.rules(&["check"]), ["no-em-dash"], "new finding");
}

#[test]
fn check_cache_follows_config_changes() {
    let project = Project::new();
    project.write("notes.txt", &format!("one {DASH} two\n"));
    assert_eq!(project.rules(&["check"]), ["no-em-dash"], "default config");
    project.write("rasp.toml", "[rules]\nno-em-dash = \"off\"\n");
    assert!(project.rules(&["check"]).is_empty(), "rule turned off");
    project.write("rasp.toml", "");
    assert_eq!(project.rules(&["check"]), ["no-em-dash"], "rule back on");
    assert_eq!(
        project.rules(&["check", "--rule", "trailing-whitespace"]),
        Vec::<String>::new(),
        "rule filter is part of the key"
    );
}

#[test]
fn fix_still_applies_after_a_cached_run() {
    let project = Project::new();
    project.write("notes.txt", "trailing   \n");
    assert_eq!(project.rules(&["check"]), ["trailing-whitespace"], "found");
    assert_eq!(project.rules(&["check"]), ["trailing-whitespace"], "cached");
    let output = project.rasp(&["check", "--fix"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    assert_eq!(
        std::fs::read_to_string(project.path().join("notes.txt")).unwrap(),
        "trailing\n",
        "fixed on disk"
    );
    assert!(project.rules(&["check"]).is_empty(), "clean afterwards");
}

#[test]
fn spell_cache_follows_config_changes() {
    let project = Project::new();
    let word = ["t", "eh"].concat();
    project.write("notes.md", &format!("{word} end\n"));
    assert_eq!(project.rules(&["spell"]), ["typos"], "typo found");
    assert_eq!(project.rules(&["spell"]), ["typos"], "cached");
    project.write("rasp.toml", "[rules]\ntypos = \"off\"\n");
    assert!(project.rules(&["spell"]).is_empty(), "typos off");
}

#[test]
fn spell_cache_follows_typos_config() {
    let word = ["t", "eh"].concat();
    let allow = format!("{word} = \"{word}\"\n");
    let configs = [
        ("_typos.toml", format!("[default.extend-words]\n{allow}")),
        ("typos.toml", format!("[default.extend-words]\n{allow}")),
        (".typos.toml", format!("[default.extend-words]\n{allow}")),
        (
            "pyproject.toml",
            format!("[tool.typos.default.extend-words]\n{allow}"),
        ),
        (
            "Cargo.toml",
            format!(
                "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n\n[package.metadata.typos.default.extend-words]\n{allow}"
            ),
        ),
    ];
    for (file, config) in configs {
        let project = Project::new();
        project.write("notes.md", &format!("{word} end\n"));
        assert_eq!(project.rules(&["spell"]), ["typos"], "{file}: typo found");
        assert_eq!(project.rules(&["spell"]), ["typos"], "{file}: cached");
        project.write(file, &config);
        assert!(
            project.rules(&["spell"]).is_empty(),
            "{file}: allowed by config"
        );
        project.write(file, &config.replace(&allow, ""));
        assert_eq!(
            project.rules(&["spell"]),
            ["typos"],
            "{file}: config edit seen"
        );
    }
}

#[test]
fn spell_cache_follows_a_typos_config_in_the_start_directory() {
    let word = ["t", "eh"].concat();
    let project = Project::new();
    std::fs::create_dir_all(project.path().join("sub")).unwrap();
    project.write("sub/notes.md", &format!("{word} end\n"));
    let spell_sub = |project: &Project| project.rules(&["spell", "sub"]);
    assert_eq!(spell_sub(&project), ["typos"], "typo found");
    assert_eq!(spell_sub(&project), ["typos"], "cached");
    project.write(
        "sub/_typos.toml",
        &format!("[default.extend-words]\n{word} = \"{word}\"\n"),
    );
    assert!(spell_sub(&project).is_empty(), "sub/_typos.toml allows it");
    project.write("sub/_typos.toml", "[default.extend-words]\n");
    assert_eq!(spell_sub(&project), ["typos"], "edit seen");
    project.write("sub/_typos.toml", "[default]\ncheck-file = false\n");
    assert!(spell_sub(&project).is_empty(), "check-file off");
}

#[test]
fn fmt_cache_follows_formatter_config() {
    let project = Project::new();
    project.write("main.js", "function f() {\n  return 1;\n}\n");
    assert!(
        project.rasp(&["fmt", "--check"]).status.success(),
        "formatted"
    );
    assert!(project.rasp(&["fmt", "--check"]).status.success(), "cached");
    assert_eq!(
        project.cached("fmt"),
        2,
        "main.js and rasp.toml cached as clean"
    );
    project.write(".prettierrc", "{ \"useTabs\": true }\n");
    assert!(
        !project.rasp(&["fmt", "--check"]).status.success(),
        "tabs now wanted"
    );
    std::fs::remove_file(project.path().join(".prettierrc")).unwrap();
    project.write("main.js", "function f() { return 1 }\n");
    assert!(
        !project.rasp(&["fmt", "--check"]).status.success(),
        "content change seen"
    );
}

#[test]
fn no_cache_env_skips_the_store() {
    let project = Project::new();
    project.write("notes.txt", "fine\n");
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["check"])
        .current_dir(project.path())
        .env("RASP_CACHE_DIR", project.cache.path())
        .env("RASP_NO_CACHE", "1")
        .output()
        .unwrap();
    assert!(output.status.success(), "check ran");
    assert_eq!(project.cached("check"), 0, "nothing stored");
}

#[test]
fn no_cache_env_still_finds_problems() {
    let project = Project::new();
    let word = ["add", "ittion"].concat();
    project.write("notes.md", &format!("An {word} to the docs.\n"));
    project.write("todo.txt", "trailing  \n");
    project.write("app.ts", "const  value=1\n");
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_rasp"))
            .args(args)
            .current_dir(project.path())
            .env("RASP_CACHE_DIR", project.cache.path())
            .env("RASP_NO_CACHE", "1")
            .env_remove("GITHUB_ACTIONS")
            .output()
            .unwrap()
    };
    let check = String::from_utf8_lossy(&run(&["check"]).stdout).into_owned();
    assert!(check.contains("trailing-whitespace"), "{check}");
    let spell = String::from_utf8_lossy(&run(&["spell"]).stdout).into_owned();
    assert!(spell.contains(&word), "{spell}");
    let fmt = run(&["fmt", "--check"]);
    assert_eq!(
        fmt.status.code(),
        Some(1),
        "{}",
        String::from_utf8_lossy(&fmt.stderr)
    );
    assert!(
        String::from_utf8_lossy(&fmt.stdout).contains("app.ts"),
        "{}",
        String::from_utf8_lossy(&fmt.stdout)
    );
    assert_eq!(project.cached("spell"), 0, "nothing stored");
}

#[test]
fn cache_clean_removes_results() {
    let project = Project::new();
    project.write("notes.txt", "fine\n");
    assert!(project.rasp(&["check"]).status.success(), "check ran");
    assert!(project.cached("check") > 0, "stored");
    let cleaned = project.rasp(&["cache", "clean"]);
    assert!(cleaned.status.success(), "cleaned");
    let printed = String::from_utf8_lossy(&cleaned.stdout);
    let (removed, took) = printed.split_once('\n').unwrap();
    assert_eq!(
        removed,
        format!("removed {}", project.cache.path().display())
    );
    assert!(took.starts_with("Cleaned the cache in "), "{printed}");
    assert!(!project.cache.path().exists(), "nothing left behind");
    assert_eq!(project.cached("check"), 0, "gone");
}

#[test]
fn oversized_files_are_reported_without_being_cached() {
    let project = Project::new();
    project.write(
        "rasp.toml",
        "[rules]\nmax-file-size = { level = \"error\", max_bytes = 64 }\n",
    );
    project.write("big.txt", &format!("{}\n", "x".repeat(200)));
    assert_eq!(project.rules(&["check"]), ["max-file-size"], "cold");
    assert_eq!(project.rules(&["check"]), ["max-file-size"], "warm");
    assert_eq!(project.cached("check"), 1, "only rasp.toml is cached");
}

#[test]
fn an_unwritable_cache_dir_changes_nothing() {
    let project = Project::new();
    project.write("notes.txt", &format!("one {DASH} two\n"));
    let blocker = project.cache.path().join("not-a-dir");
    std::fs::write(&blocker, "").unwrap();
    let check = |key: &str, value: &Path| {
        let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
            .args(["check", "--format", "json"])
            .current_dir(project.path())
            .env(key, value)
            .env_remove("GITHUB_ACTIONS")
            .output()
            .unwrap();
        let value: Value = serde_json::from_slice(&output.stdout).unwrap();
        (output.status.code(), value["diagnostics"].clone())
    };
    let expected = check("RASP_NO_CACHE", Path::new("1"));
    assert_eq!(check("RASP_CACHE_DIR", &blocker), expected, "first run");
    assert_eq!(check("RASP_CACHE_DIR", &blocker), expected, "second run");
}

#[test]
fn results_of_deleted_projects_are_reported_and_cleaned() {
    let Project { dir, cache } = Project::new();
    std::fs::write(dir.path().join("notes.txt"), "fine\n").unwrap();
    let gone = Project { dir, cache };
    assert!(gone.rasp(&["check"]).status.success(), "check ran");
    let Project { dir, cache } = gone;
    drop(dir);
    let project = Project {
        dir: tempfile::tempdir().unwrap(),
        cache,
    };
    project.write("rasp.toml", "");
    let stale =
        |project: &Project| project.json(&["cache", "stats", "--json"])["stale_repos"].clone();
    assert_eq!(stale(&project), 1, "reported");
    let cleaned = project.rasp(&["cache", "clean"]);
    assert!(
        String::from_utf8_lossy(&cleaned.stdout).contains("1 project that no longer exists"),
        "{}",
        String::from_utf8_lossy(&cleaned.stdout)
    );
    assert_eq!(stale(&project), 0, "removed");
}

#[test]
fn i18n_usage_cache_follows_usage_functions() {
    let project = Project::new();
    std::fs::create_dir_all(project.path().join("messages")).unwrap();
    std::fs::create_dir_all(project.path().join("src")).unwrap();
    project.write("package.json", r#"{"dependencies":{"next-intl":"4.0.0"}}"#);
    project.write("messages/en.json", r#"{"Home":{"a":"A"}}"#);
    project.write(
        "src/app.tsx",
        "import {useTranslations} from \"next-intl\";\nexport function App() {\n  const t = useTranslations(\"Home\");\n  return [t(\"a\"), say(\"Home.nope\")];\n}\n",
    );
    let undefined = |project: &Project| {
        project.json(&["i18n", "check", "--format", "json"])["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|d| d["rule"] == "i18n/undefined-key")
            .count()
    };
    assert_eq!(undefined(&project), 0, "say is not a usage function");
    project.write("rasp.toml", "[i18n.usage]\nfunctions = [\"say\"]\n");
    assert_eq!(undefined(&project), 1, "now it is");
    project.write("rasp.toml", "");
    assert_eq!(undefined(&project), 0, "and not again");
}

#[test]
fn fmt_reports_files_that_are_not_utf8_the_same_with_and_without_the_cache() {
    let project = Project::new();
    project.write("main.js", "const a = 1;\n");
    let mut wide = vec![0xFF, 0xFE];
    wide.extend("const  b = 2;\n".encode_utf16().flat_map(u16::to_le_bytes));
    std::fs::write(project.path().join("wide.js"), wide).unwrap();
    let printed = |output: Output| {
        let text = format!(
            "{}{}{:?}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr),
            output.status.code()
        );
        text.lines()
            .filter(|line| !line.starts_with("Scanned "))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let uncached = printed(
        Command::new(env!("CARGO_BIN_EXE_rasp"))
            .args(["fmt", "--check"])
            .current_dir(project.path())
            .env("RASP_NO_CACHE", "1")
            .env_remove("GITHUB_ACTIONS")
            .output()
            .unwrap(),
    );
    assert!(
        uncached.contains("wide.js could not be read as UTF-8 text"),
        "{uncached}"
    );
    assert_eq!(printed(project.rasp(&["fmt", "--check"])), uncached);
    assert_eq!(printed(project.rasp(&["fmt", "--check"])), uncached);
    project.write("other.js", "const  c = 3;\n");
    project.write("biome.json", r#"{ "files": { "includes": ["main.js"] } }"#);
    let skipped = printed(
        Command::new(env!("CARGO_BIN_EXE_rasp"))
            .args(["fmt", "--check"])
            .current_dir(project.path())
            .env("RASP_NO_CACHE", "1")
            .env_remove("GITHUB_ACTIONS")
            .output()
            .unwrap(),
    );
    assert!(
        skipped.contains("wide.js could not be read as UTF-8 text"),
        "{skipped}"
    );
    assert!(!skipped.contains("other.js"), "{skipped}");
    assert_eq!(printed(project.rasp(&["fmt", "--check"])), skipped);
}

#[test]
fn a_relative_cache_dir_is_one_folder_under_the_project_root_and_never_checked() {
    let project = Project::new();
    std::fs::create_dir_all(project.path().join("src")).unwrap();
    project.write("src/main.js", "const a = 1;\n");
    let run = |cwd: &Path, args: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
            .args(args)
            .current_dir(cwd)
            .env("RASP_CACHE_DIR", "rcache")
            .env_remove("RASP_NO_CACHE")
            .env_remove("GITHUB_ACTIONS")
            .output()
            .unwrap();
        format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    };
    let src = project.path().join("src");
    for _ in 0..2 {
        for cwd in [src.as_path(), project.path()] {
            for command in ["check", "spell"] {
                let printed = run(cwd, &[command]);
                assert!(!printed.contains("rcache"), "{command}: {printed}");
            }
        }
    }
    assert!(project.path().join("rcache/results").is_dir());
    assert!(!src.join("rcache").exists());
    let stats: Value = serde_json::from_str(&run(&src, &["cache", "stats", "--json"])).unwrap();
    let dir = stats.get("dir").and_then(Value::as_str).unwrap();
    let expected = project
        .path()
        .canonicalize()
        .unwrap()
        .join("rcache/results");
    assert!(Path::new(dir).starts_with(&expected), "{dir}");
    assert_eq!(
        std::fs::read_to_string(project.path().join("rcache/.gitignore")).unwrap(),
        "*\n"
    );
    drop(project.rasp(&["check"]));
    assert!(project.cache.path().join("results").is_dir());
    assert!(!project.cache.path().join(".gitignore").exists());
}

#[test]
fn fmt_reports_a_file_that_is_not_utf8_under_a_broken_config_the_same_with_and_without_the_cache() {
    let project = Project::new();
    std::fs::write(
        project.path().join("latin.ts"),
        b"const value = \"\xe9t\xe9\";\n",
    )
    .unwrap();
    project.write(".prettierrc", "{\"semi\": false,,}\n");
    let printed = |output: Output| {
        let text = format!(
            "{}{}{:?}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr),
            output.status.code()
        );
        text.lines()
            .filter(|line| !line.starts_with("Scanned "))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let args = ["fmt", "--check", "--log-level", "debug"];
    let uncached = printed(
        Command::new(env!("CARGO_BIN_EXE_rasp"))
            .args(args)
            .current_dir(project.path())
            .env("RASP_NO_CACHE", "1")
            .env_remove("GITHUB_ACTIONS")
            .output()
            .unwrap(),
    );
    assert!(
        uncached.contains("latin.ts could not be read as UTF-8 text"),
        "{uncached}"
    );
    assert!(!uncached.contains("failed latin.ts"), "{uncached}");
    assert_eq!(printed(project.rasp(&args)), uncached);
    assert_eq!(printed(project.rasp(&args)), uncached);
}

#[test]
fn spell_reads_files_up_to_its_own_limit_and_warns_past_it() {
    let project = Project::new();
    project.write(
        "rasp.toml",
        "[rules]\nmax-file-size = { level = \"error\", max_bytes = 64 }\n",
    );
    let word = ["t", "eh"].concat();
    project.write("small.txt", &format!("{word}\n"));
    project.write("large.txt", &format!("{word}\n{}\n", "x".repeat(2 << 20)));
    let huge = std::fs::File::create(project.path().join("huge.txt")).unwrap();
    std::io::Write::write_all(&mut &huge, format!("{word}\n").as_bytes()).unwrap();
    huge.set_len(65 << 20).unwrap();
    drop(huge);
    let spelled = |project: &Project| {
        let output = project.rasp(&["spell", "--format", "json"]);
        let value: Value = serde_json::from_slice(&output.stdout).unwrap();
        let mut paths: Vec<String> = value
            .get("diagnostics")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|d| d.get("path").and_then(Value::as_str))
            .map(str::to_owned)
            .collect();
        paths.sort();
        (paths, String::from_utf8_lossy(&output.stderr).into_owned())
    };
    for run in ["cold", "warm"] {
        let (paths, stderr) = spelled(&project);
        assert_eq!(paths, ["large.txt", "small.txt"], "{run}");
        assert_eq!(stderr.matches("warning: ").count(), 1, "{run}: {stderr}");
        assert!(
            stderr.contains(
                "warning: huge.txt is 65 MiB, over the 64 MiB that rasp spell reads, so it was not checked"
            ),
            "{run}: {stderr}"
        );
    }
}

#[test]
fn fmt_reports_a_broken_config_once_with_and_without_the_cache() {
    let project = Project::new();
    project.write("a.ts", "const a = 1\n");
    project.write("b.ts", "const b = 2\n");
    project.write(".prettierrc", "{\"semi\": false,,}\n");
    let printed = |output: Output| {
        let text = format!(
            "{}{}{:?}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr),
            output.status.code()
        );
        text.lines()
            .filter(|line| !line.starts_with("Scanned "))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let uncached = printed(
        Command::new(env!("CARGO_BIN_EXE_rasp"))
            .args(["fmt", "--check"])
            .current_dir(project.path())
            .env("RASP_NO_CACHE", "1")
            .env_remove("GITHUB_ACTIONS")
            .output()
            .unwrap(),
    );
    assert_eq!(
        uncached.matches("failed .prettierrc").count(),
        1,
        "{uncached}"
    );
    assert!(uncached.ends_with("Some(2)"), "{uncached}");
    assert_eq!(printed(project.rasp(&["fmt", "--check"])), uncached);
    assert_eq!(printed(project.rasp(&["fmt", "--check"])), uncached);
}

#[test]
fn concurrent_runs_share_the_store() {
    let project = Project::new();
    for i in 0..300 {
        project.write(&format!("f{i}.txt"), &format!("line {i} {DASH} here\n"));
    }
    let expected = project.rules(&["check"]);
    assert_eq!(expected.len(), 300, "one finding per file");
    std::fs::remove_dir_all(project.cache.path()).unwrap();
    let outputs: Vec<Output> = std::thread::scope(|scope| {
        let mut runs = Vec::new();
        for _ in 0..4 {
            runs.push(scope.spawn(|| project.rasp(&["check", "--format", "json"])));
        }
        runs.into_iter().map(|run| run.join().unwrap()).collect()
    });
    for output in &outputs {
        let value: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(
            value["diagnostics"].as_array().map(Vec::len),
            Some(300),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    assert_eq!(
        project.cached("check"),
        301,
        "every file once, plus rasp.toml"
    );
    assert_eq!(
        project.rules(&["check"]),
        expected,
        "warm run after the race"
    );
}

fn rasp_with_cap(dir: &Path, cache: &Path, cap: &str, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(args)
        .current_dir(dir)
        .env("RASP_CACHE_DIR", cache)
        .env("RASP_CACHE_MAX_SIZE", cap)
        .env_remove("GITHUB_ACTIONS")
        .output()
        .unwrap()
}

#[test]
fn cache_stats_shows_the_limit_from_the_environment() {
    let project = Project::new();
    let stats = |cap: &str| -> Value {
        let output = rasp_with_cap(
            project.path(),
            project.cache.path(),
            cap,
            &["cache", "stats", "--json"],
        );
        serde_json::from_slice(&output.stdout).unwrap()
    };
    assert_eq!(stats("")["limit"]["bytes"], 1_u64 << 30, "1 GB by default");
    assert_eq!(stats("2 GB")["limit"]["bytes"], 2_u64 << 30);
    assert!(stats("off")["limit"]["bytes"].is_null());
    let text = rasp_with_cap(
        project.path(),
        project.cache.path(),
        "500mb",
        &["cache", "stats"],
    );
    let text = String::from_utf8_lossy(&text.stdout);
    assert!(
        text.contains("limit     500.0 MiB, all projects use "),
        "{text}"
    );
    let bad = rasp_with_cap(
        project.path(),
        project.cache.path(),
        "lots",
        &["cache", "stats"],
    );
    assert_ne!(bad.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&bad.stderr).contains("RASP_CACHE_MAX_SIZE"));
}

#[test]
fn the_cache_drops_the_project_used_least_recently_when_over_the_limit() {
    let cache = tempfile::tempdir().unwrap();
    let projects: Vec<tempfile::TempDir> = (0..3)
        .map(|index| {
            let dir = tempfile::tempdir().unwrap();
            std::fs::write(dir.path().join("rasp.toml"), "").unwrap();
            for file in 0..40 {
                std::fs::write(
                    dir.path().join(format!("note{index}_{file}.md")),
                    format!("# Note {file}\n\nSome words for project {index}.\n"),
                )
                .unwrap();
            }
            dir
        })
        .collect();
    let results = cache.path().join("results");
    let repos = || -> usize {
        std::fs::read_dir(&results).map_or(0, |dir| {
            dir.filter_map(Result::ok)
                .filter(|e| e.path().is_dir())
                .count()
        })
    };
    let mut one = 0_u64;
    for (index, project) in projects.iter().enumerate() {
        drop(std::fs::remove_file(results.join(".capped")));
        let cap = if index < 2 {
            "off".to_owned()
        } else {
            format!("{}", (one * 5) >> 1)
        };
        let output = rasp_with_cap(project.path(), cache.path(), &cap, &["check"]);
        assert!(output.status.code().is_some(), "{output:?}");
        if index == 0 {
            let stats = rasp_with_cap(
                project.path(),
                cache.path(),
                "off",
                &["cache", "stats", "--json"],
            );
            let stats: Value = serde_json::from_slice(&stats.stdout).unwrap();
            one = stats["bytes"].as_u64().unwrap();
            assert!(one > 0, "{stats}");
        }
        std::thread::sleep(std::time::Duration::from_millis(1100));
    }
    assert_eq!(repos(), 2, "the first project was dropped to fit");
    let first = rasp_with_cap(
        projects[0].path(),
        cache.path(),
        "off",
        &["cache", "stats", "--json"],
    );
    let first: Value = serde_json::from_slice(&first.stdout).unwrap();
    assert_eq!(first["entries"], 0, "{first}");
}

fn stores(dir: &Path) -> Vec<std::path::PathBuf> {
    let mut found = Vec::new();
    let mut folders = vec![dir.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|ext| ext == "bin") {
                found.push(path);
            }
        }
    }
    found.sort();
    found
}

fn lines_with_dashes(project: &Project, count: usize) {
    for number in 0..count {
        std::fs::create_dir_all(project.path().join(format!("part {}", number % 9))).unwrap();
        project.write(
            &format!("part {}/f{number}.txt", number % 9),
            &format!("line {number} {DASH} here\n"),
        );
    }
}

#[test]
fn a_run_on_one_file_leaves_the_results_of_the_project_alone() {
    let project = Project::new();
    lines_with_dashes(&project, 400);
    let all = project.rules(&["check"]);
    assert_eq!(all.len(), 400);
    let whole = stores(project.cache.path());
    assert_eq!(whole.len(), 1, "{whole:?}");
    let before = std::fs::read(&whole[0]).unwrap();
    project.write("part 3/f3.txt", "one \u{2014} two \u{2014} three\n");
    for _ in 0..3 {
        assert_eq!(project.rules(&["check", "part 3/f3.txt"]).len(), 2);
    }
    let now = stores(project.cache.path());
    assert_eq!(now.len(), 2, "{now:?}");
    assert_eq!(std::fs::read(&whole[0]).unwrap(), before);
    assert!(
        std::fs::metadata(&now[0]).unwrap().len() < 1000,
        "only the changed file is stored apart: {now:?}"
    );
    assert_eq!(project.rules(&["check"]).len(), 401);
    assert_eq!(project.cached("check"), 401, "every file and rasp.toml");
}

#[test]
fn a_damaged_store_never_hides_a_finding() {
    let project = Project::new();
    lines_with_dashes(&project, 40);
    let expected = project.rules(&["check"]);
    assert_eq!(expected.len(), 40);
    let store = stores(project.cache.path()).remove(0);
    let whole = std::fs::read(&store).unwrap();
    for at in (0..whole.len()).step_by(499) {
        let mut damaged = whole.clone();
        damaged[at] ^= 0x01;
        std::fs::write(&store, damaged).unwrap();
        assert_eq!(project.rules(&["check"]), expected, "byte {at} flipped");
        std::fs::write(&store, &whole[..at]).unwrap();
        assert_eq!(project.rules(&["check"]), expected, "cut at {at}");
    }
}

#[test]
fn findings_stay_the_same_while_files_change_between_runs() {
    let project = Project::new();
    lines_with_dashes(&project, 200);
    for round in 0..4 {
        for number in (round..200).step_by(17) {
            let text = "a \u{2014} b\n".repeat(round + 1);
            project.write(&format!("part {}/f{number}.txt", number % 9), &text);
        }
        std::fs::remove_file(project.path().join(format!("part {round}/f{round}.txt"))).unwrap();
        let cached = project.rasp(&["check", "--format", "github"]);
        let fresh = Command::new(env!("CARGO_BIN_EXE_rasp"))
            .args(["check", "--format", "github"])
            .current_dir(project.path())
            .env("RASP_NO_CACHE", "1")
            .output()
            .unwrap();
        let findings = |run: &Output| -> Vec<String> {
            String::from_utf8_lossy(&run.stdout)
                .lines()
                .filter(|line| line.starts_with("::warning"))
                .map(str::to_owned)
                .collect()
        };
        assert!(findings(&fresh).len() >= 200 - 4);
        assert_eq!(findings(&cached), findings(&fresh), "round {round}");
    }
}

#[cfg(unix)]
#[test]
fn no_file_is_skipped_when_only_few_files_may_be_open() {
    let project = Project::new();
    for number in 0..3000 {
        std::fs::create_dir_all(project.path().join(format!("d{}", number % 900))).unwrap();
        project.write(&format!("d{}/f{number}.txt", number % 900), "text\n");
    }
    project.write("d7/z.txt", &format!("a {DASH} b\n"));
    for _ in 0..5 {
        let run = Command::new("sh")
            .args(["-c", "ulimit -n 24; exec \"$0\" check --quiet"])
            .arg(env!("CARGO_BIN_EXE_rasp"))
            .current_dir(project.path())
            .env("RASP_NO_CACHE", "1")
            .env("RAYON_NUM_THREADS", "16")
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&run.stderr);
        assert!(!said.contains("skipped"), "{said}");
    }
}
