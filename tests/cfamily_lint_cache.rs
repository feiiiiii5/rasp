#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

type Finding = (String, u64, u64, String, String);

struct Project {
    _dir: tempfile::TempDir,
    root: PathBuf,
    cache: PathBuf,
    log: PathBuf,
    wrapper: PathBuf,
}

fn project(tidy: &Path) -> Project {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let root = base.join("repo");
    let cache = base.join("cache");
    let log = base.join("runs.log");
    let wrapper = base.join("clang-tidy");
    std::fs::write(
        &wrapper,
        format!(
            "#!/bin/sh\necho run >> '{}'\nexec '{}' \"$@\"\n",
            log.display(),
            tidy.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)).unwrap();
    for (rel, text) in [
        (
            "src/main.cpp",
            "#include \"a.inc\"\n\nint main() { return twice(1); }\n",
        ),
        (
            "src/other.cpp",
            "#include \"a.inc\"\n\nint other() { return twice(2); }\n",
        ),
        (
            "src/flag.c",
            "#ifdef FEATURE\nint flag(int *p) { return sizeof(p) / sizeof(int *); }\n#endif\nint unused;\n",
        ),
        (
            "src/twins.cpp",
            "#include \"twin.inc\"\n\nint twins() { return twin(1); }\n",
        ),
        (
            "src/sub/twin.cpp",
            "#include \"../../include/twin.inc\"\n\nint other_twin() { return twin(2); }\n",
        ),
        (
            "include/twin.inc",
            "inline int twin(int v) {\n  int *p = &v;\n  return sizeof(p) / sizeof(int *);\n}\n",
        ),
        (
            "src/needs.cpp",
            "#include \"gen/config.inc\"\n\nint needs() { return config(); }\n",
        ),
        (
            "src/keep.c",
            "int keep(int *p) { return sizeof(p) / sizeof(int *); }\nint zero(void) {\n  int a = 0;\n  return 1 / a;\n}\n",
        ),
        (
            "include/a.inc",
            "inline int twice(int v) {\n  int *p = &v;\n  return v * 2 + sizeof(p) / sizeof(int *);\n}\n",
        ),
    ] {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    _ = Command::new("git")
        .args(["init", "-q"])
        .current_dir(&root)
        .status()
        .unwrap();
    let project = Project {
        _dir: dir,
        root,
        cache,
        log,
        wrapper,
    };
    project.database("-DFEATURE");
    project
}

impl Project {
    fn database(&self, define: &str) {
        let entries: Vec<serde_json::Value> = [
            "src/main.cpp",
            "src/other.cpp",
            "src/flag.c",
            "src/keep.c",
            "src/twins.cpp",
            "src/sub/twin.cpp",
            "src/needs.cpp",
        ]
        .iter()
        .map(|rel| {
            let compiler = if Path::new(rel)
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("c"))
            {
                "clang"
            } else {
                "clang++"
            };
            serde_json::json!({
                "directory": self.root.to_string_lossy(),
                "file": rel,
                "arguments": [compiler, "-I", "include", define, "-c", rel],
            })
        })
        .collect();
        std::fs::create_dir_all(self.root.join("build")).unwrap();
        std::fs::write(
            self.root.join("build/compile_commands.json"),
            serde_json::to_string(&entries).unwrap(),
        )
        .unwrap();
    }

    fn write(&self, rel: &str, text: &str) {
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(self.root.join(rel), text).unwrap();
    }

    fn runs(&self) -> usize {
        std::fs::read_to_string(&self.log).map_or(0, |log| log.lines().count())
    }

    fn lint(&self, cached: bool) -> Vec<Finding> {
        let mut command = Command::new(env!("CARGO_BIN_EXE_rasp"));
        _ = command
            .args(["lint", "--output-format", "json", "."])
            .current_dir(&self.root)
            .env("RASP_CLANG_TIDY", &self.wrapper)
            .env("RASP_CACHE_DIR", &self.cache)
            .env_remove("GITHUB_ACTIONS");
        if !cached {
            _ = command.env("RASP_NO_CACHE", "1");
        }
        let output = command.output().unwrap();
        let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap_or_else(|e| {
            panic!(
                "rasp lint printed invalid JSON ({e}): {}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            )
        });
        let mut found: Vec<Finding> = value["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|d| d["rule"].as_str().unwrap().starts_with("clang-tidy/"))
            .map(|d| {
                (
                    d["path"].as_str().unwrap().to_owned(),
                    d["line"].as_u64().unwrap(),
                    d["column"].as_u64().unwrap(),
                    d["rule"].as_str().unwrap().to_owned(),
                    d["message"].as_str().unwrap().to_owned(),
                )
            })
            .collect();
        found.sort();
        found
    }

    fn cached_matches_uncached(&self, step: &str) -> Vec<Finding> {
        let cached = self.lint(true);
        let uncached = self.lint(false);
        assert_eq!(cached, uncached, "{step}: the cached run differs");
        let before = self.runs();
        assert_eq!(self.lint(true), uncached, "{step}: the warm run differs");
        assert_eq!(self.runs(), before, "{step}: the warm run ran clang-tidy");
        uncached
    }
}

fn official() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("RASP_PARITY_CLANG_TIDY") {
        return Some(PathBuf::from(path));
    }
    assert!(
        std::env::var_os("CI").is_none(),
        "RASP_PARITY_CLANG_TIDY must point at the official clang-tidy binary in CI"
    );
    None
}

#[test]
fn cached_clang_tidy_results_match_an_uncached_run_after_every_change() {
    let Some(tidy) = official() else {
        return;
    };
    let project = project(&tidy);

    let start = project.cached_matches_uncached("start");
    assert!(
        start.iter().any(|(path, ..)| path == "include/a.inc"),
        "{start:?}"
    );
    assert!(
        start.iter().all(|(path, ..)| !path.contains("..")),
        "{start:?}"
    );
    assert_eq!(
        start
            .iter()
            .filter(|(path, _, _, rule, _)| path == "include/twin.inc"
                && rule == "clang-tidy/bugprone-sizeof-expression")
            .count(),
        1,
        "a header reached under two spellings is reported once: {start:?}"
    );
    assert!(
        start
            .iter()
            .any(|(path, _, _, rule, _)| path == "src/needs.cpp"
                && rule == "clang-tidy/clang-diagnostic-error"),
        "{start:?}"
    );
    assert!(
        start.windows(2).all(|pair| pair[0] != pair[1]),
        "a header warning reached from two TUs is reported once: {start:?}"
    );
    assert!(
        start.iter().any(|(path, ..)| path == "src/flag.c"),
        "FEATURE is defined: {start:?}"
    );

    let before = project.runs();
    project.write(
        "include/a.inc",
        "inline int twice(int v) {\n  int *p = &v;\n  int *q = p;\n  return v * 2 + sizeof(q) / sizeof(int *);\n}\n",
    );
    let header = project.lint(true);
    assert_eq!(
        project.runs() - before,
        2,
        "only the two TUs that include a.inc rerun"
    );
    assert_eq!(header, project.lint(false), "header edit");
    assert_ne!(header, start, "the header edit moves the warning");
    let header = project.cached_matches_uncached("header edit");

    std::fs::create_dir_all(project.root.join("include/gen")).unwrap();
    project.write(
        "include/gen/config.inc",
        "inline int config() {\n  int *p = 0;\n  return sizeof(p) / sizeof(int *);\n}\n",
    );
    let created = project.cached_matches_uncached("missing include created");
    assert!(
        !created
            .iter()
            .any(|(path, _, _, rule, _)| path == "src/needs.cpp"
                && rule == "clang-tidy/clang-diagnostic-error"),
        "{created:?}"
    );
    assert!(
        created
            .iter()
            .any(|(path, ..)| path == "include/gen/config.inc"),
        "{created:?}"
    );

    project.write("src/a.inc", "inline int twice(int v) { return v * 2; }\n");
    let shadowed = project.cached_matches_uncached("new shadowing header");
    assert!(
        !shadowed.iter().any(|(path, ..)| path == "include/a.inc"),
        "src/a.inc now shadows include/a.inc: {shadowed:?}"
    );
    assert_ne!(shadowed, header);

    project.database("-DOTHER");
    let flags = project.cached_matches_uncached("compile flag change");
    assert!(
        !flags.iter().any(|(path, ..)| path == "src/flag.c"),
        "FEATURE is undefined: {flags:?}"
    );

    project.write(".clang-tidy", "Checks: '-*,bugprone-sizeof-expression'\n");
    let narrowed = project.cached_matches_uncached("new .clang-tidy");
    project.write(".clang-tidy", "Checks: '-*,clang-analyzer-*'\n");
    let changed = project.cached_matches_uncached(".clang-tidy edit");
    assert!(!narrowed.is_empty() && !changed.is_empty());
    assert_ne!(narrowed, changed, "{narrowed:?}");
}
