use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

fn official() -> Option<(PathBuf, PathBuf)> {
    if let (Some(java), Some(jar)) = (
        std::env::var_os("RASP_PARITY_JAVA"),
        std::env::var_os("RASP_PARITY_KTLINT"),
    ) {
        return Some((PathBuf::from(java), PathBuf::from(jar)));
    }
    assert!(
        std::env::var_os("CI").is_none(),
        "RASP_PARITY_JAVA and RASP_PARITY_KTLINT must point at Java and the official ktlint in CI"
    );
    None
}

const FILES: &[(&str, &str)] = &[
    (
        "src/main/kotlin/App.kt",
        "package demo\nimport java.io.File\nfun main( ) {\n  val x=1\n    println( x )\n}\n",
    ),
    (
        "src/main/kotlin/Model.kt",
        "package demo\n\nclass Model(val name:String,val age:Int){\n    fun greet():String{ return \"hi \"+name }\n}\n",
    ),
    (
        "build.gradle.kts",
        "plugins {\n  kotlin(\"jvm\") version \"2.3.0\"\n}\n",
    ),
];

type Key = (String, u64, u64, String);

fn project(extra: &[(&str, &str)]) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    _ = Command::new("git")
        .args(["init", "-q"])
        .current_dir(&root)
        .status()
        .unwrap();
    for (rel, text) in FILES.iter().chain(extra) {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    (dir, root)
}

fn ktlint(java: &Path, jar: &Path, root: &Path, args: &[&str]) -> std::process::Output {
    Command::new(java)
        .args(["-Xlog:disable", "-Xlog:all=warning:stderr"])
        .arg("-jar")
        .arg(jar)
        .args(args)
        .args(FILES.iter().map(|(rel, _)| *rel))
        .current_dir(root)
        .output()
        .unwrap()
}

fn ktlint_findings(java: &Path, jar: &Path, root: &Path) -> BTreeSet<Key> {
    let reports = tempfile::tempdir().unwrap();
    let report = reports.path().join("ktlint.json");
    let reporter = format!("--reporter=json,output={}", report.display());
    drop(ktlint(java, jar, root, &[&reporter, "--log-level=error"]));
    let value: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&report).unwrap()).unwrap();
    let mut keys = BTreeSet::new();
    for report in value.as_array().unwrap() {
        let file = PathBuf::from(report["file"].as_str().unwrap());
        let rel = dunce::simplified(&file)
            .strip_prefix(dunce::simplified(root))
            .unwrap_or(&file)
            .to_string_lossy()
            .replace('\\', "/");
        for error in report["errors"].as_array().unwrap() {
            _ = keys.insert((
                rel.clone(),
                error["line"].as_u64().unwrap(),
                error["column"].as_u64().unwrap(),
                format!(
                    "ktlint/{}",
                    error["rule"].as_str().unwrap().replace(':', "/")
                ),
            ));
        }
    }
    keys
}

fn rasp(root: &Path, java: &Path, args: &[&str]) -> std::process::Output {
    rasp_with(root, java, args, &[])
}

fn rasp_with(
    root: &Path,
    java: &Path,
    args: &[&str],
    envs: &[(&str, &str)],
) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(args)
        .current_dir(root)
        .env("RASP_JAVA", java)
        .env_remove("RASP_KTLINT")
        .env_remove("GITHUB_ACTIONS")
        .envs(envs.iter().copied())
        .output()
        .unwrap()
}

fn rasp_findings(root: &Path, java: &Path) -> BTreeSet<Key> {
    findings(&rasp(root, java, &["lint", "--output-format", "json", "."]))
}

fn findings(output: &std::process::Output) -> BTreeSet<Key> {
    assert!(
        output.status.code().is_some_and(|code| code < 2),
        "rasp lint failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap_or_else(|e| {
        panic!(
            "rasp lint printed invalid JSON ({e}): {}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    });
    value["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| {
            (
                d["path"].as_str().unwrap().to_owned(),
                d["line"].as_u64().unwrap(),
                d["column"].as_u64().unwrap(),
                d["rule"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

#[test]
fn lint_matches_ktlint() {
    let Some((java, jar)) = official() else {
        return;
    };
    let (_dir, root) = project(&[]);
    let want = ktlint_findings(&java, &jar, &root);
    assert!(want.len() > 5, "the corpus triggers ktlint");
    assert_eq!(rasp_findings(&root, &java), want);
}

#[test]
fn lint_respects_editorconfig_and_rasp_rules() {
    let Some((java, jar)) = official() else {
        return;
    };
    let (_dir, root) = project(&[(
        ".editorconfig",
        "root = true\n\n[*.{kt,kts}]\nindent_size = 2\nktlint_standard_no-unused-imports = disabled\n",
    )]);
    let want = ktlint_findings(&java, &jar, &root);
    assert!(
        want.iter()
            .all(|k| k.3 != "ktlint/standard/no-unused-imports"),
        "editorconfig applies"
    );
    assert_eq!(rasp_findings(&root, &java), want);
    std::fs::write(
        root.join("rasp.toml"),
        "[rules]\n\"ktlint/standard/paren-spacing\" = \"off\"\n",
    )
    .unwrap();
    let filtered: BTreeSet<Key> = want
        .into_iter()
        .filter(|k| k.3 != "ktlint/standard/paren-spacing")
        .collect();
    assert_eq!(rasp_findings(&root, &java), filtered);
}

#[test]
fn fmt_and_fix_match_ktlint_format() {
    let Some((java, jar)) = official() else {
        return;
    };
    let (_expected_dir, expected) = project(&[]);
    drop(ktlint(
        &java,
        &jar,
        &expected,
        &["--format", "--log-level=error"],
    ));
    for args in [&["fmt", "."][..], &["lint", "--fix", "."][..]] {
        let (_dir, root) = project(&[]);
        drop(rasp(&root, &java, args));
        for (rel, original) in FILES {
            let got = std::fs::read_to_string(root.join(rel)).unwrap();
            assert_ne!(got, *original, "{rel} was rewritten by rasp {args:?}");
            assert_eq!(
                got,
                std::fs::read_to_string(expected.join(rel)).unwrap(),
                "{rel} differs from ktlint --format after rasp {args:?}"
            );
        }
    }
}

#[test]
fn a_ktlint_setting_formats_a_project_whose_build_names_ktfmt() {
    let Some((java, _)) = official() else {
        return;
    };
    let build = (
        "build.gradle.kts",
        "spotless {\n    kotlin {\n        ktfmt()\n    }\n}\n",
    );
    let config = (
        ".editorconfig",
        "root = true\n[*.{kt,kts}]\nktlint_code_style = ktlint_official\n",
    );
    for (extra, formats) in [(&[build][..], false), (&[build, config][..], true)] {
        let (_dir, root) = project(extra);
        let output = rasp(&root, &java, &["fmt", "."]);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(
            stderr.contains("left the Kotlin files"),
            !formats,
            "{stderr}"
        );
        for (rel, original) in FILES.iter().filter(|(rel, _)| rel.starts_with("src")) {
            let got = std::fs::read_to_string(root.join(rel)).unwrap();
            assert_eq!(got != *original, formats, "{rel}\n{stderr}");
        }
    }
}

#[test]
fn jvm_log_lines_on_stdout_leave_lint_and_fmt_intact() {
    let Some((java, jar)) = official() else {
        return;
    };
    let noisy = [
        ("JAVA_TOOL_OPTIONS", "-Xlog:gc=info"),
        ("RASP_NO_CACHE", "1"),
    ];
    let (_dir, root) = project(&[]);
    let want = ktlint_findings(&java, &jar, &root);
    let lint = rasp_with(
        &root,
        &java,
        &["lint", "--output-format", "json", "."],
        &noisy,
    );
    assert_eq!(findings(&lint), want);
    let (_expected_dir, expected) = project(&[]);
    drop(ktlint(
        &java,
        &jar,
        &expected,
        &["--format", "--log-level=error"],
    ));
    let (_formatted_dir, formatted) = project(&[]);
    drop(rasp_with(&formatted, &java, &["fmt", "."], &noisy));
    for (rel, _) in FILES {
        assert_eq!(
            std::fs::read_to_string(formatted.join(rel)).unwrap(),
            std::fs::read_to_string(expected.join(rel)).unwrap(),
            "{rel} differs from ktlint --format when the JVM logs to stdout"
        );
    }
}

#[test]
fn fmt_check_formats_kotlin_in_one_batch_without_writing() {
    let Some((java, jar)) = official() else {
        return;
    };
    let nested = [
        ("nested/.editorconfig", "[*.kt]\nindent_size = 2\n"),
        (
            "nested/Two.kt",
            "package demo\n\nfun two( ):Int{\n        return 2\n}\n",
        ),
    ];
    let broken = ("src/main/kotlin/Broken.kt", "fun main( {\n");
    let (_expected_dir, expected) = project(&nested);
    let targets: Vec<&str> = FILES
        .iter()
        .chain(&nested)
        .map(|(rel, _)| *rel)
        .filter(|rel| {
            Path::new(rel).extension().is_some_and(|ext| {
                ext.eq_ignore_ascii_case("kt") || ext.eq_ignore_ascii_case("kts")
            })
        })
        .collect();
    drop(
        Command::new(&java)
            .arg("-jar")
            .arg(&jar)
            .args(["--format", "--log-level=error"])
            .args(&targets)
            .current_dir(&expected)
            .output()
            .unwrap(),
    );
    let all: Vec<(&str, &str)> = nested.iter().copied().chain([broken]).collect();
    let (_dir, root) = project(&all);
    let check = rasp(&root, &java, &["fmt", "--check", "."]);
    let printed = format!(
        "{}{}",
        String::from_utf8_lossy(&check.stdout),
        String::from_utf8_lossy(&check.stderr)
    );
    assert!(!check.status.success(), "check fails: {printed}");
    assert!(
        printed.contains("Broken.kt") && printed.contains("Not a valid Kotlin file"),
        "invalid file reported: {printed}"
    );
    for rel in &targets {
        assert!(printed.contains(rel), "{rel} listed: {printed}");
        let original = FILES
            .iter()
            .chain(&nested)
            .find(|(name, _)| name == rel)
            .map(|(_, text)| *text)
            .unwrap();
        assert_eq!(
            std::fs::read_to_string(root.join(rel)).unwrap(),
            original,
            "{rel} untouched by --check"
        );
    }
    drop(rasp(&root, &java, &["fmt", "."]));
    for rel in &targets {
        assert_eq!(
            std::fs::read_to_string(root.join(rel)).unwrap(),
            std::fs::read_to_string(expected.join(rel)).unwrap(),
            "{rel} matches ktlint --format"
        );
    }
}

fn rasp_cached(root: &Path, java: &Path, cache: Option<&Path>, args: &[&str]) -> String {
    let mut command = Command::new(env!("CARGO_BIN_EXE_rasp"));
    _ = command
        .args(args)
        .current_dir(root)
        .env("RASP_JAVA", java)
        .env("NO_COLOR", "1")
        .env_remove("RASP_KTLINT")
        .env_remove("GITHUB_ACTIONS");
    _ = match cache {
        Some(dir) => command
            .env("RASP_CACHE_DIR", dir)
            .env_remove("RASP_NO_CACHE"),
        None => command.env("RASP_NO_CACHE", "1"),
    };
    let output = command.output().unwrap();
    let time = regex::Regex::new(r"\b\d+(?:\.\d+)?(?:ns|µs|us|ms|s)\b").unwrap();
    format!(
        "exit {:?}\n{}",
        output.status.code(),
        time.replace_all(
            &format!(
                "{}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            ),
            "<time>"
        )
    )
}

#[test]
fn cached_kotlin_fmt_matches_an_uncached_run() {
    let Some((java, _jar)) = official() else {
        return;
    };
    let (_dir, root) = project(&[(
        "src/main/kotlin/Clean.kt",
        "package demo\n\nfun clean(): Int = 1\n",
    )]);
    let cache = tempfile::tempdir().unwrap();
    let check = ["fmt", "--check", "."];
    let uncached = rasp_cached(&root, &java, None, &check);
    assert!(uncached.contains("App.kt"), "ktlint ran: {uncached}");
    assert_eq!(
        rasp_cached(&root, &java, Some(cache.path()), &check),
        uncached,
        "cold"
    );
    assert_eq!(
        rasp_cached(&root, &java, Some(cache.path()), &check),
        uncached,
        "warm"
    );
    std::fs::write(
        root.join(".editorconfig"),
        "[*.{kt,kts}]\nindent_size = 2\n",
    )
    .unwrap();
    let configured = rasp_cached(&root, &java, None, &check);
    assert_ne!(configured, uncached, "editorconfig changes the result");
    assert_eq!(
        rasp_cached(&root, &java, Some(cache.path()), &check),
        configured,
        "after an editorconfig change"
    );
}

#[test]
fn paths_with_non_ascii_names_are_linted_and_formatted_without_a_utf8_locale() {
    let Some((java, jar)) = official() else {
        return;
    };
    let source = FILES[1].1;
    let named = "src/main/kotlin/Caf\u{e9}.kt";
    let bracketed = "src/main/kotlin/[id].kt";
    let plain = [("LC_ALL", "C"), ("RASP_NO_CACHE", "1")];
    let (_dir, root) = project(&[(named, source), (bracketed, source)]);
    let found = findings(&rasp_with(
        &root,
        &java,
        &["lint", "--output-format", "json", "."],
        &plain,
    ));
    let rules = |path: &str| -> BTreeSet<(u64, u64, String)> {
        found
            .iter()
            .filter(|key| key.0 == path)
            .map(|key| (key.1, key.2, key.3.clone()))
            .filter(|key| key.2 != "ktlint/standard/filename")
            .collect()
    };
    let want = rules("src/main/kotlin/Model.kt");
    assert!(!want.is_empty(), "ktlint reports the ASCII path");
    assert_eq!(rules(named), want);
    assert_eq!(rules(bracketed), want);
    let (_expected_dir, expected) = project(&[]);
    drop(ktlint(
        &java,
        &jar,
        &expected,
        &["--format", "--log-level=error"],
    ));
    drop(rasp_with(&root, &java, &["fmt", "."], &plain));
    for path in ["src/main/kotlin/Model.kt", named, bracketed] {
        assert_eq!(
            std::fs::read_to_string(root.join(path)).unwrap(),
            std::fs::read_to_string(expected.join("src/main/kotlin/Model.kt")).unwrap(),
            "{path}"
        );
    }
}

const TABLE_IN_WHEN: &str = r#"fun table(kind: Int) =
    when (kind) {
        1 -> """
            | name | size |
            |------|------|
              || second
            """.trimIndent()
        2 -> """
            |margin
            |  deeper
            """.trimMargin()
        else -> "none"
    }
"#;

const OPERATOR_IN_WHEN: &str = r#"fun valid(kind: Any, ready: Boolean): Boolean =
    when (kind) {
        is Int -> kind == 2
        else -> ready
            || kind == "x"
    }
"#;

const OPERATOR_FORMATTED: &str = r#"fun valid(
    kind: Any,
    ready: Boolean,
): Boolean =
    when (kind) {
        is Int -> {
            kind == 2
        }

        else -> {
            ready ||
                kind == "x"
        }
    }
"#;

const TABLE_ROWS: [&str; 5] = [
    "\n            | name | size |\n",
    "\n            |------|------|\n",
    "\n              || second\n",
    "\n            |margin\n",
    "\n            |  deeper\n",
];

#[test]
fn lines_that_start_with_a_bar_in_a_when_branch_keep_their_text() {
    let Some((java, _)) = official() else {
        return;
    };
    let sources = [
        ("src/main/kotlin/Table.kt", TABLE_IN_WHEN),
        ("src/main/kotlin/Operator.kt", OPERATOR_IN_WHEN),
    ];
    for args in [&["fmt", "."][..], &["lint", "--fix", "."][..]] {
        let (_dir, root) = project(&sources);
        for run in 1..=2 {
            drop(rasp(&root, &java, args));
            let table = std::fs::read_to_string(root.join(sources[0].0)).unwrap();
            for row in TABLE_ROWS {
                assert!(
                    table.contains(row),
                    "run {run} of rasp {args:?} lost {row:?}:\n{table}"
                );
            }
            assert_eq!(
                std::fs::read_to_string(root.join(sources[1].0)).unwrap(),
                OPERATOR_FORMATTED,
                "run {run} of rasp {args:?}"
            );
        }
    }
}

#[test]
fn stdin_keeps_a_leading_bar_in_a_when_branch() {
    let Some((java, _)) = official() else {
        return;
    };
    let (_dir, root) = project(&[]);
    let mut child = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "--stdin-filepath", "src/main/kotlin/Operator.kt"])
        .env("RASP_JAVA", &java)
        .env("RASP_NO_CACHE", "1")
        .current_dir(&root)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    std::io::Write::write_all(
        &mut child.stdin.take().unwrap(),
        OPERATOR_IN_WHEN.as_bytes(),
    )
    .unwrap();
    let output = child.wait_with_output().unwrap();
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        OPERATOR_FORMATTED
    );
}

const ACCESSORS_AFTER_SEMICOLONS: &str = r#"class Counter {
    var count = 1; private set
    var total by lazy { 1 }; @Synchronized internal set // note
    var size: Int = 1; get() = field; set(value) { field = value }
    var last = 2; /* kept */ private set; val next = 3

    fun update(): Int {
        val local = 1; set(local)
        return local
    }

    fun set(value: Int) = value

    val sample = """
        var count = 1; private set
        var quoted = 1;
            private set
    """
}

var top = 1; private set
"#;

const ACCESSORS_FORMATTED: &str = r#"class Counter {
    var count = 1
        private set
    var total by lazy { 1 }
        @Synchronized internal set // note
    var size: Int = 1
        get() = field
        set(value) {
            field = value
        }
    var last = 2
        // kept
        private set
    val next = 3

    fun update(): Int {
        val local = 1
        set(local)
        return local
    }

    fun set(value: Int) = value

    val sample = """
        var count = 1; private set
        var quoted = 1;
            private set
    """
}

var top = 1
    private set
"#;

#[test]
fn an_accessor_after_a_semicolon_stays_valid_kotlin() {
    let Some((java, _)) = official() else {
        return;
    };
    let name = "src/main/kotlin/Counter.kt";
    for args in [&["fmt", "."][..], &["lint", "--fix", "."][..]] {
        let (_dir, root) = project(&[(name, ACCESSORS_AFTER_SEMICOLONS)]);
        for run in 1..=2 {
            drop(rasp(&root, &java, args));
            assert_eq!(
                std::fs::read_to_string(root.join(name)).unwrap(),
                ACCESSORS_FORMATTED,
                "run {run} of rasp {args:?}"
            );
        }
    }
}

const LOOPS_WITHOUT_BODIES: &str = r#"class Drain {
    var count = 1; get() = field

    fun run(queue: java.util.Queue<Int>) {
        while (queue.poll() != null); set(0)
        while (queue.poll() != null); set(count) { it }
        for (i in 1..2); set(1)
        if (queue.isEmpty()); set(2)
    }

    val sql = """
        begin;
        set role admin;
        var a = 1;
            private set
        var b = 1; private set
    """
    val text = "a; ${count.let { if (it > 1) "b; private set" else "c" }}"; private set
}
"#;

const LOOPS_FORMATTED: &str = r#"class Drain {
    var count = 1
        get() = field

    fun run(queue: java.util.Queue<Int>) {
        while (queue.poll() != null);
        set(0)
        while (queue.poll() != null);
        set(count) { it }
        for (i in 1..2);
        set(1)
        if (queue.isEmpty()) ;
        set(2)
    }

    val sql = """
        begin;
        set role admin;
        var a = 1;
            private set
        var b = 1; private set
    """
    val text = "a; ${count.let { if (it > 1) "b; private set" else "c" }}"
        private set
}
"#;

const LOOPS_IN_A_SCRIPT: &str = "fun set(i: Int) {}\nval y = 2;\nset(0)\nwhile (y > 2); set(0)\n";

const SCRIPT_FORMATTED: &str = "fun set(i: Int) {}\nval y = 2;\nset(0)\nwhile (y > 2);\nset(0)\n";

const EMPTY_ELSE: &str =
    "fun run(a: Boolean) {\n    if (a) set(1) else; set(0)\n    val  b = 1\n}\n";

#[test]
fn semicolons_of_empty_loops_and_of_text_stay() {
    let Some((java, _)) = official() else {
        return;
    };
    let files = [
        (
            "src/main/kotlin/Drain.kt",
            LOOPS_WITHOUT_BODIES,
            LOOPS_FORMATTED,
        ),
        ("drain.main.kts", LOOPS_IN_A_SCRIPT, SCRIPT_FORMATTED),
        ("src/main/kotlin/Else.kt", EMPTY_ELSE, EMPTY_ELSE),
    ];
    let sources = files.map(|(name, source, _)| (name, source));
    std::thread::scope(|scope| {
        for args in [&["fmt", "."][..], &["lint", "--fix", "."][..]] {
            let (java, sources) = (&java, &sources);
            drop(scope.spawn(move || {
                let (_dir, root) = project(sources);
                for run in 1..=2 {
                    drop(rasp(&root, java, args));
                    for (name, _, expected) in files {
                        assert_eq!(
                            std::fs::read_to_string(root.join(name)).unwrap(),
                            expected,
                            "{name} after run {run} of rasp {args:?}"
                        );
                    }
                }
            }));
        }
    });
}
