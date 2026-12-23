#![cfg(feature = "js")]

use std::path::{Path, PathBuf};
use std::process::Command;

const PRETTIERRC: &str = r#"{
  "overrides": [
    { "files": ["lerna.json", "sidebars/*.json"], "options": { "parser": "json-stringify" } },
    { "files": "settings.json", "options": { "parser": "json5" } },
    { "files": "lwc/*.html", "options": { "parser": "lwc" } }
  ]
}
"#;

const FILES: &[(&str, &str)] = &[
    (".prettierrc", PRETTIERRC),
    (
        "lerna.json",
        "{\"packages\": [\"packages/*\"], \"version\": \"independent\"}\n",
    ),
    (
        "sidebars/guide.json",
        "{\"docs\": {\"Introduction\": [\"getting-started\", \"setup\"], \"Upgrade\": [\"v30\"]}}\n",
    ),
    ("settings.json", "{\"name\": \"x\", 'list': [1, 2,],}\n"),
    (
        "plain.json",
        "{\"packages\": [\"packages/*\"], \"version\": \"independent\"}\n",
    ),
    (
        "lwc/card.html",
        "<template><p   class={css}>{label}</p></template>\n",
    ),
    ("readme.md", "* one\n* two\n"),
];

fn prettier() -> PathBuf {
    if let Some(path) = std::env::var_os("RASP_PARITY_PRETTIER") {
        return PathBuf::from(path);
    }
    let names: &[&str] = if cfg!(windows) {
        &["prettier.cmd", "prettier.exe"]
    } else {
        &["prettier"]
    };
    std::env::var_os("PATH")
        .map_or_default(|paths| {
            std::env::split_paths(&paths)
                .flat_map(|dir| names.iter().map(move |name| dir.join(name)))
                .collect::<Vec<_>>()
        })
        .into_iter()
        .find(|path| path.is_file())
        .unwrap_or_else(|| panic!("prettier must be installed to run the parity tests"))
}

fn project() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    std::fs::create_dir_all(dir.path().join(".git")).unwrap_or_else(|error| panic!("{error}"));
    for (rel, text) in FILES {
        let path = dir.path().join(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap_or_else(|error| panic!("{error}"));
        }
        std::fs::write(path, text).unwrap_or_else(|error| panic!("{error}"));
    }
    dir
}

fn read(root: &Path, rel: &str) -> String {
    std::fs::read_to_string(root.join(rel)).unwrap_or_else(|error| panic!("{rel}: {error}"))
}

#[test]
fn the_parser_option_picks_the_language_as_in_prettier() {
    let expected = project();
    let formatted = Command::new(prettier())
        .args([
            "--write",
            "lerna.json",
            "sidebars",
            "settings.json",
            "plain.json",
            "readme.md",
        ])
        .current_dir(expected.path())
        .output()
        .unwrap_or_else(|error| panic!("{error}"));
    assert!(
        formatted.status.success(),
        "{}",
        String::from_utf8_lossy(&formatted.stderr)
    );

    let actual = project();
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .arg("fmt")
        .current_dir(actual.path())
        .env("NO_COLOR", "1")
        .output()
        .unwrap_or_else(|error| panic!("{error}"));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");

    for rel in [
        "lerna.json",
        "sidebars/guide.json",
        "settings.json",
        "plain.json",
        "readme.md",
    ] {
        assert_eq!(
            read(actual.path(), rel),
            read(expected.path(), rel),
            "{rel}"
        );
    }
    assert_ne!(
        read(actual.path(), "lerna.json"),
        read(actual.path(), "plain.json"),
        "json-stringify was not applied"
    );
    assert_eq!(
        read(actual.path(), "lwc/card.html"),
        FILES[5].1,
        "a file set to an unsupported parser is left as written"
    );
    assert!(
        stderr.contains("lwc/card.html is set to prettier's `lwc` parser"),
        "{stderr}"
    );
    assert!(!stderr.contains("option `parser`"), "{stderr}");
}

#[test]
fn a_parser_for_the_whole_project_only_reaches_files_of_its_language() {
    let kept = [
        (".prettierrc.yml", "parser: typescript\nsemi: true\n"),
        ("list.json", "[\"a\", \"b\"]\n"),
        ("workflow.yaml", "on: push\nname: build\n"),
        ("note.md", "hello\n"),
        ("page.html", "<p>hi</p>\n"),
        ("page.css", "a {\n  color: red;\n}\n"),
    ];
    let dir = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    std::fs::create_dir_all(dir.path().join(".git")).unwrap_or_else(|error| panic!("{error}"));
    for (rel, text) in kept.into_iter().chain([("code.ts", "let a = 1\n")]) {
        std::fs::write(dir.path().join(rel), text).unwrap_or_else(|error| panic!("{error}"));
    }
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .arg("fmt")
        .current_dir(dir.path())
        .env("NO_COLOR", "1")
        .output()
        .unwrap_or_else(|error| panic!("{error}"));
    let stderr = String::from_utf8_lossy(&output.stderr);
    for (rel, text) in kept {
        assert_eq!(read(dir.path(), rel), text, "{rel}: {stderr}");
    }
    assert_eq!(read(dir.path(), "code.ts"), "let a = 1;\n");
    assert!(output.status.success(), "{stderr}");
}
