use std::process::Command;

#[test]
fn a_project_without_supported_languages_has_nothing_to_report() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("README.md"), "# docs only\n").unwrap();
    std::fs::write(dir.path().join("config.yml"), "key: value\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["deadcode", "--reporter", "json"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "{}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("nothing to analyze"));
}

fn write(root: &std::path::Path, files: &[(&str, &str)]) {
    for (rel, text) in files {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
}

fn deadcode(root: &std::path::Path, args: &[&str]) -> (String, String, Option<i32>) {
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .arg("deadcode")
        .args(args)
        .current_dir(root)
        .env("NO_COLOR", "1")
        .output()
        .unwrap();
    (
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
        output.status.code(),
    )
}

const NESTED: &[(&str, &str)] = &[
    (".gitignore", "ignored/\n"),
    (
        "web/package.json",
        "{\"name\":\"web\",\"private\":true,\"main\":\"src/index.ts\",\"dependencies\":{\"left-pad\":\"1.3.0\"}}\n",
    ),
    (
        "web/src/index.ts",
        "import { used } from './lib';\nconsole.log(used);\n",
    ),
    (
        "web/src/lib.ts",
        "export const used = 1;\nexport const unused = 2;\n",
    ),
    (
        "web/packages/ui/package.json",
        "{\"name\":\"ui\",\"dependencies\":{\"is-odd\":\"3.0.1\"}}\n",
    ),
    (
        "api/pyproject.toml",
        "[project]\nname = \"api\"\nversion = \"0.1.0\"\ndependencies = []\n",
    ),
    (
        "api/app.py",
        "def used():\n    return 1\n\n\ndef unused_handler():\n    return 2\n\n\nprint(used())\n",
    ),
    (
        "tools/cli/Cargo.toml",
        "[package]\nname = \"cli\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\nregex = \"1\"\n",
    ),
    ("tools/cli/src/main.rs", "fn main() {}\n"),
    (
        "ignored/package.json",
        "{\"name\":\"ignored\",\"dependencies\":{\"is-even\":\"1.0.0\"}}\n",
    ),
];

#[test]
fn projects_in_subfolders_are_found_when_the_root_has_no_manifest() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), NESTED);
    let (stdout, stderr, code) = deadcode(dir.path(), &[]);
    assert_eq!(code, Some(1), "{stdout}{stderr}");
    for expected in [
        "left-pad  web/package.json:",
        "unused  web/src/lib.ts:2:14",
        "api/app.py:5: unused function 'unused_handler'",
        "tools/cli/Cargo.toml:7: unused-dependency unused dependency 'regex'",
    ] {
        assert!(
            stdout.contains(expected),
            "missing {expected:?} in\n{stdout}"
        );
    }
    assert!(!stdout.contains("is-odd"), "{stdout}");
    assert!(!stdout.contains("is-even"), "{stdout}");
    assert!(!stderr.contains("nothing to analyze"), "{stderr}");
}

#[test]
fn lang_limits_discovery_to_the_languages_asked_for() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), NESTED);
    let (stdout, stderr, _) = deadcode(dir.path(), &["--lang", "rust"]);
    assert!(
        stdout.contains("tools/cli/Cargo.toml:7"),
        "{stdout}{stderr}"
    );
    assert!(!stdout.contains("web/"), "{stdout}");
    assert!(!stdout.contains("api/"), "{stdout}");
}

#[test]
fn a_manifest_at_the_root_turns_discovery_off() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), NESTED);
    write(
        dir.path(),
        &[
            (
                "Cargo.toml",
                "[package]\nname = \"top\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
            ),
            ("src/main.rs", "fn main() {}\n"),
        ],
    );
    let (stdout, stderr, code) = deadcode(dir.path(), &[]);
    assert_eq!(code, Some(0), "{stdout}{stderr}");
    assert!(!stdout.contains("web/"), "{stdout}");
    assert!(!stdout.contains("tools/cli"), "{stdout}");
}

#[test]
fn loose_python_files_are_analyzed_when_no_project_is_found() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        &[
            ("scripts/report.py", "def stale():\n    return 1\n"),
            ("env/lib/site.py", "def vendored():\n    return 1\n"),
        ],
    );
    std::fs::write(dir.path().join("env/pyvenv.cfg"), "home = /usr\n").unwrap();
    std::fs::create_dir_all(dir.path().join("env/bin")).unwrap();
    std::fs::write(dir.path().join("env/bin/python"), "").unwrap();
    let (stdout, stderr, code) = deadcode(dir.path(), &[]);
    assert_eq!(code, Some(1), "{stdout}{stderr}");
    assert!(
        stdout.contains("scripts/report.py:1: unused function 'stale'"),
        "{stdout}"
    );
    assert!(!stdout.contains("vendored"), "{stdout}");
}

#[test]
fn nothing_to_analyze_names_what_was_looked_for() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), &[("docs/README.md", "# docs\n")]);
    let (stdout, stderr, code) = deadcode(dir.path(), &[]);
    assert_eq!(code, Some(0), "{stdout}{stderr}");
    assert!(
        stderr.contains("found no package.json, pyproject.toml, setup.py, setup.cfg, requirements*.txt, Cargo.toml or Python file in "),
        "{stderr}"
    );
    assert!(
        stderr.contains("or its subfolders, nothing to analyze"),
        "{stderr}"
    );
}

const MIXED: &[(&str, &str)] = &[
    (
        "package.json",
        "{\"name\":\"demo\",\"private\":true,\"main\":\"src/index.ts\"}\n",
    ),
    (
        "src/index.ts",
        "import { used } from './lib';\nimport { b } from './odd,name';\nconsole.log(used, b);\n",
    ),
    (
        "src/lib.ts",
        "export const used = 1;\nexport const unused = 2;\n",
    ),
    (
        "src/odd,name.ts",
        "export const b = 1;\nexport const spare = 2;\n",
    ),
    (
        "pyproject.toml",
        "[project]\nname = \"demo\"\nversion = \"0.1.0\"\n",
    ),
    (
        "app.py",
        "import os\n\ndef used():\n    return 1\n\ndef unused_func():\n    return 2\n\nprint(used())\n",
    ),
];

#[test]
fn markdown_reporter_writes_one_table_per_section() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), MIXED);
    let (stdout, stderr, code) = deadcode(dir.path(), &["--reporter", "markdown"]);
    assert_eq!(code, Some(1), "{stdout}{stderr}");
    assert!(stdout.starts_with("# Dead code report\n"), "{stdout}");
    assert!(stdout.contains("## Unused exports (2)"), "{stdout}");
    assert!(
        stdout.contains("| unused | src/lib.ts:2:14 | error |"),
        "{stdout}"
    );
    assert!(stdout.contains("## python (2)"), "{stdout}");
    assert!(
        stdout.contains("| unused_func | function | app.py:6 | 60% |"),
        "{stdout}"
    );
    assert!(
        stdout.contains("| os | import | app.py:1 | 90% |"),
        "{stdout}"
    );
}

#[test]
fn codeclimate_reporter_writes_unique_fingerprinted_issues() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), MIXED);
    let (stdout, stderr, code) = deadcode(dir.path(), &["--reporter", "codeclimate"]);
    assert_eq!(code, Some(1), "{stdout}{stderr}");
    let issues: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    let issues = issues.as_array().unwrap();
    assert_eq!(issues.len(), 4, "{stdout}");
    let mut fingerprints: Vec<&str> = issues
        .iter()
        .map(|issue| issue["fingerprint"].as_str().unwrap())
        .collect();
    fingerprints.sort_unstable();
    fingerprints.dedup();
    assert_eq!(fingerprints.len(), 4, "{stdout}");
    let function = issues
        .iter()
        .find(|issue| issue["check_name"] == "V103")
        .unwrap_or_else(|| panic!("{stdout}"));
    assert_eq!(function["description"], "unused function 'unused_func'");
    assert_eq!(function["location"]["path"], "app.py");
    assert_eq!(function["location"]["lines"]["begin"], 6);
    assert_eq!(function["location"]["lines"]["end"], 7);
    assert_eq!(function["severity"], "major");
    let (again, _, _) = deadcode(dir.path(), &["--reporter", "codeclimate"]);
    assert_eq!(stdout, again, "fingerprints are stable across runs");
}

#[test]
fn github_actions_reporter_escapes_annotation_properties() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), MIXED);
    let (stdout, stderr, code) = deadcode(dir.path(), &["--reporter", "github-actions"]);
    assert_eq!(code, Some(1), "{stdout}{stderr}");
    let lines: Vec<&str> = stdout.lines().collect();
    for expected in [
        "::error file=src/lib.ts,line=2,col=14,title=Unused exports::unused",
        "::error file=src/odd%2Cname.ts,line=2,col=14,title=Unused exports::spare",
        "::error file=app.py,line=1,endLine=1,title=V104::unused import 'os'",
        "::error file=app.py,line=6,endLine=7,title=V103::unused function 'unused_func'",
    ] {
        assert!(lines.contains(&expected), "{expected}\n{stdout}");
    }
}

#[test]
fn whitelist_reporter_and_make_whitelist_print_vulture_whitelists() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        &MIXED
            .iter()
            .copied()
            .filter(|(path, _)| matches!(*path, "app.py" | "pyproject.toml"))
            .collect::<Vec<_>>(),
    );
    let expected = "os  # unused import (app.py:1)\nunused_func  # unused function (app.py:6)\n";
    for args in [&["--reporter", "whitelist"][..], &["--make-whitelist"][..]] {
        let (stdout, stderr, code) = deadcode(dir.path(), args);
        assert_eq!(code, Some(1), "{args:?}: {stdout}{stderr}");
        assert_eq!(stdout, expected, "{args:?}");
    }
    std::fs::write(dir.path().join("whitelist.py"), expected).unwrap();
    let (stdout, stderr, code) = deadcode(dir.path(), &[]);
    assert_eq!(code, Some(0), "{stdout}{stderr}");
}

#[test]
fn python_names_used_in_a_file_with_another_encoding_are_used() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        &[
            (
                "a.py",
                "def helper(x):\n    return x\n\n\ndef other(x):\n    return x\n",
            ),
            ("bad.py", "from a import other\nprint \"x\"\nother(1)\n"),
        ],
    );
    std::fs::write(
        dir.path().join("latin.py"),
        b"# -*- coding: latin-1 -*-\nfrom a import helper\nX = \"\xe9\"\nhelper(X)\n",
    )
    .unwrap();
    let (stdout, stderr, code) = deadcode(dir.path(), &["--lang", "python"]);
    assert_eq!(stdout, "a.py:5: unused function 'other' (60% confidence)\n");
    assert!(stderr.contains("skipped bad.py: "), "{stderr}");
    assert_eq!(code, Some(1));
}

fn dependencies_after_fix(
    lock: Option<(&str, &str)>,
    files: &[(&str, &str)],
    script: &str,
    names: &[&str],
) -> Vec<String> {
    let dir = tempfile::tempdir().unwrap();
    let dependencies: serde_json::Map<String, serde_json::Value> = names
        .iter()
        .map(|name| ((*name).to_owned(), "1.0.0".into()))
        .collect();
    let manifest = serde_json::json!({
        "name": "shop",
        "version": "1.0.0",
        "main": "index.js",
        "scripts": { "build": script },
        "devDependencies": dependencies,
    });
    write(
        dir.path(),
        &[
            ("package.json", &manifest.to_string()),
            ("index.js", "export const total = 1;\n"),
        ],
    );
    write(dir.path(), files);
    if let Some(lock) = lock {
        write(dir.path(), &[lock]);
    }
    for _ in 0..2 {
        drop(deadcode(dir.path(), &["--fix"]));
    }
    let text = std::fs::read_to_string(dir.path().join("package.json")).unwrap();
    let manifest: serde_json::Value = serde_json::from_str(&text).unwrap();
    manifest["devDependencies"]
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect()
}

#[test]
fn fix_keeps_a_tool_that_a_script_runs_when_nothing_is_installed() {
    for (script, name) in [
        ("next build", "next"),
        ("vite", "vite"),
        ("eslint .", "eslint"),
        ("prettier --check .", "prettier"),
        ("tsc && biome check", "@biomejs/biome"),
        ("ng build", "@angular/cli"),
        ("nest build", "@nestjs/cli"),
        ("react-scripts build", "react-scripts"),
        ("playwright test", "@playwright/test"),
        ("prisma generate", "prisma"),
        ("electron-builder", "electron-builder"),
        ("cross-env MODE=a webpack", "webpack-cli"),
        ("stylish-check .", "@acme/tools"),
        ("npx stylish-check .", "@acme/tools"),
        ("node index.js", "@acme/tools"),
    ] {
        assert_eq!(
            dependencies_after_fix(None, &[], script, &[name]),
            [name],
            "{script}"
        );
    }
}

#[test]
fn fix_removes_an_unused_package_that_the_lock_file_describes() {
    let lock = Some((
        "pnpm-lock.yaml",
        "lockfileVersion: '9.0'\n\npackages:\n\n  '@acme/vite@1.0.0':\n    hasBin: true\n\n  '@types/eslint@1.0.0':\n    resolution: {integrity: a}\n\n  eslint@1.0.0:\n    hasBin: true\n\n  left-pad@1.0.0:\n    resolution: {integrity: b}\n\n  vite@1.0.0:\n    hasBin: true\n\nsnapshots:\n",
    ));
    assert_eq!(
        dependencies_after_fix(lock, &[], "vite build", &["@acme/vite", "left-pad", "vite"]),
        ["vite"]
    );
    assert_eq!(
        dependencies_after_fix(lock, &[], "eslint .", &["@types/eslint", "eslint"]),
        ["eslint"]
    );
}

#[test]
fn fix_reads_tool_names_from_the_lock_file() {
    let names = ["@acme/tools", "left-pad"];
    for lock in [
        (
            "package-lock.json",
            r#"{"lockfileVersion":3,"packages":{"":{"name":"shop"},"node_modules/@acme/tools":{"version":"1.0.0","bin":{"stylish-check":"cli.js"}},"node_modules/left-pad":{"version":"1.0.0"}}}"#,
        ),
        (
            "pnpm-lock.yaml",
            "lockfileVersion: '9.0'\n\nimporters:\n\n  .:\n    devDependencies: {}\n\npackages:\n\n  '@acme/tools@1.0.0':\n    resolution: {integrity: a}\n    hasBin: true\n\n  left-pad@1.0.0:\n    resolution: {integrity: b}\n\nsnapshots:\n\n  '@acme/tools@1.0.0': {}\n",
        ),
        (
            "yarn.lock",
            "# lock\n\n__metadata:\n  version: 8\n\n\"@acme/tools@npm:1.0.0\":\n  version: 1.0.0\n  bin:\n    stylish-check: cli.js\n  languageName: node\n\n\"left-pad@npm:1.0.0\":\n  version: 1.0.0\n  languageName: node\n",
        ),
        (
            "bun.lock",
            "{\n  \"lockfileVersion\": 1,\n  \"packages\": {\n    \"@acme/tools\": [\"@acme/tools@1.0.0\", \"\", { \"bin\": { \"stylish-check\": \"cli.js\" } }, \"a\"],\n    \"left-pad\": [\"left-pad@1.0.0\", \"\", {}, \"b\"],\n  }\n}\n",
        ),
    ] {
        let windows = lock.1.replace('\n', "\r\n");
        for text in [lock.1, &windows] {
            assert_eq!(
                dependencies_after_fix(Some((lock.0, text)), &[], "stylish-check .", &names),
                ["@acme/tools"],
                "{} {}",
                lock.0,
                text.contains('\r')
            );
        }
    }
}

#[test]
fn fix_keeps_a_tool_whose_script_has_the_same_name() {
    let lock = "lockfileVersion: '9.0'\n\npackages:\n\n  '@acme/tools@1.0.0':\n    resolution: {integrity: a}\n    hasBin: true\n\n  left-pad@1.0.0:\n    resolution: {integrity: b}\n\nsnapshots:\n\n  '@acme/tools@1.0.0': {}\n";
    for script in [
        "npx stylish-check .",
        "stylish-check .",
        "pnpm exec stylish-check .",
        "NODE_ENV=x bunx stylish-check .",
    ] {
        let folder = tempfile::tempdir().unwrap();
        let manifest = format!(
            "{{\"name\":\"shop\",\"main\":\"index.js\",\"scripts\":{{\"stylish-check\":\"{script}\"}},\"devDependencies\":{{\"@acme/tools\":\"1.0.0\",\"left-pad\":\"1.0.0\"}}}}"
        );
        write(
            folder.path(),
            &[
                ("package.json", &manifest),
                ("index.js", "console.log(1);\n"),
                ("pnpm-lock.yaml", lock),
            ],
        );
        drop(deadcode(folder.path(), &["--fix"]));
        let fixed = std::fs::read_to_string(folder.path().join("package.json")).unwrap();
        assert!(fixed.contains("@acme/tools"), "{script}");
        assert!(!fixed.contains("left-pad"), "{script}");
    }
}

const LEFT_PAD: (&str, &str) = (
    "package-lock.json",
    r#"{"lockfileVersion":3,"packages":{"node_modules/left-pad":{"version":"1.0.0"},"node_modules/next":{"version":"1.0.0","bin":{"next":"next"}},"node_modules/nuxt":{"version":"1.0.0","bin":{"nuxt":"nuxt"}},"node_modules/react":{"version":"1.0.0"},"node_modules/react-dom":{"version":"1.0.0"},"node_modules/svelte":{"version":"1.0.0"},"node_modules/vue":{"version":"1.0.0"}}}"#,
);

#[test]
fn fix_keeps_a_framework_and_what_it_needs() {
    for (files, script, names) in [
        (&[][..], "next build", &["next", "react", "react-dom"][..]),
        (&[], "nuxt build", &["nuxt", "vue"]),
        (
            &[("nuxt.config.ts", "export default defineNuxtConfig({});\n")],
            "node index.js",
            &["nuxt", "vue"],
        ),
        (
            &[("next.config.js", "module.exports = {};\n")],
            "node index.js",
            &["next", "react", "react-dom"],
        ),
        (
            &[("src/a.vue", "<template><b /></template>\n")],
            "node index.js",
            &["vue"],
        ),
        (&[("src/a.svelte", "<b />\n")], "node index.js", &["svelte"]),
        (
            &[("src/a.jsx", "export const a = <b />;\n")],
            "node index.js",
            &["react"],
        ),
    ] {
        for (lock, spare) in [(Some(LEFT_PAD), false), (None, true)] {
            let mut all = names.to_vec();
            all.insert(0, "left-pad");
            let mut wanted = names.to_vec();
            if spare {
                wanted.insert(0, "left-pad");
            }
            assert_eq!(
                dependencies_after_fix(lock, files, script, &all),
                wanted,
                "{script} {files:?}"
            );
        }
    }
}

#[test]
fn fix_says_how_many_dependencies_it_kept() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        &[
            (
                "package.json",
                "{\"name\":\"shop\",\"main\":\"index.js\",\"dependencies\":{\"left-pad\":\"1.0.0\"}}\n",
            ),
            ("index.js", "export const total = 1;\n"),
        ],
    );
    let (out, err, _) = deadcode(dir.path(), &["--fix"]);
    assert!(out.contains("left-pad"), "{out}{err}");
    assert!(err.contains("kept 1 dependencies"), "{err}");
    write(
        dir.path(),
        &[(
            "node_modules/left-pad/package.json",
            "{\"name\":\"left-pad\"}\n",
        )],
    );
    let (_, err, _) = deadcode(dir.path(), &["--fix"]);
    assert!(err.contains("1 dependencies"), "{err}");
    assert!(!err.contains("kept"), "{err}");
    let manifest = std::fs::read_to_string(dir.path().join("package.json")).unwrap();
    assert!(!manifest.contains("left-pad"), "{manifest}");
}
