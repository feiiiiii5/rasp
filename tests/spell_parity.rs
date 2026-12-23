use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;

fn official() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("RASP_PARITY_TYPOS") {
        return Some(PathBuf::from(path));
    }
    assert!(
        std::env::var_os("CI").is_none(),
        "RASP_PARITY_TYPOS must point at the official typos binary in CI"
    );
    None
}

fn misspelled(parts: &[&str]) -> String {
    parts.concat()
}

fn project(files: &[(&str, String)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    _ = Command::new("git")
        .args(["init", "-q"])
        .current_dir(dir.path())
        .status()
        .unwrap();
    for (path, text) in files {
        let file = dir.path().join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }
    dir
}

fn configured() -> tempfile::TempDir {
    let the = misspelled(&["t", "eh"]);
    let addition = misspelled(&["add", "ittion"]);
    let basically = misspelled(&["basic", "ly"]);
    let kept = misspelled(&["fla", "te"]);
    let prefix = misspelled(&["b", "a"]);
    project(&[
        (
            "_typos.toml",
            format!(
                "[default]\nextend-ignore-re = [\"SKIP\\\\(.*?\\\\)\"]\n\n[default.extend-words]\n{kept} = \"{kept}\"\n\n[files]\nextend-exclude = [\"generated/\"]\n\n[type.md]\nextend-ignore-words-re = [\"^{prefix}\"]\n"
            ),
        ),
        (
            "README.md",
            format!("An {addition} to {the} docs.\nWe {basically} use {kept}.\nSKIP({the})\n"),
        ),
        ("notes.txt", format!("It {basically} works.\n")),
        ("generated/out.txt", format!("{the}\n")),
        (".hidden/notes.txt", format!("{the}\n")),
        (&format!("{addition}.txt"), "clean\n".to_owned()),
        ("Cargo.toml", format!("# {the}\n")),
        ("server.crt", format!("{the}\n")),
    ])
}

fn rasp_findings(dir: &Path, args: &[&str]) -> BTreeSet<(String, usize, String)> {
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["spell", "--format", "json"])
        .args(args)
        .current_dir(dir)
        .env_remove("GITHUB_ACTIONS")
        .output()
        .unwrap();
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap_or_else(|_| {
        panic!(
            "rasp printed JSON: {}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    });
    report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|diagnostic| {
            let message = diagnostic["message"].as_str().unwrap();
            let word = message.split('`').nth(1).unwrap().to_owned();
            let line = if message.starts_with("file name") {
                0
            } else {
                usize::try_from(diagnostic["line"].as_u64().unwrap()).unwrap()
            };
            (diagnostic["path"].as_str().unwrap().to_owned(), line, word)
        })
        .collect()
}

fn edge_cases() -> tempfile::TempDir {
    let the = misspelled(&["t", "eh"]);
    let dir = project(&[
        (
            "_typos.toml",
            "[files]\nextend-exclude = [\"vendor/\"]\n".to_owned(),
        ),
        ("vendor/lib.txt", format!("{the}\n")),
        (
            "pkg/_typos.toml",
            format!("[default.extend-words]\n{the} = \"{the}\"\n"),
        ),
        ("pkg/a.txt", format!("{the}\n")),
        ("ui/__snapshots__/view.snap", format!("{the}\n")),
        ("app.min.js", format!("var a=\"{the}\";\n")),
    ]);
    let utf16: Vec<u8> = [0xFF, 0xFE]
        .into_iter()
        .chain(
            format!("{the} end\n")
                .encode_utf16()
                .flat_map(u16::to_le_bytes),
        )
        .collect();
    std::fs::write(dir.path().join("utf16.txt"), utf16).unwrap();
    let latin1: Vec<u8> = [b"ca".as_slice(), b"f\xe9 "]
        .concat()
        .into_iter()
        .chain(format!("{the}\n").into_bytes())
        .collect();
    std::fs::write(dir.path().join("latin1.txt"), latin1).unwrap();
    let beside: Vec<u8> = [the.as_bytes(), b"\xe9@host\n"].concat();
    std::fs::write(dir.path().join("latin1_at.txt"), beside).unwrap();
    let blob: Vec<u8> = [0, 0, 0]
        .into_iter()
        .chain(format!("{the}\n").into_bytes())
        .collect();
    std::fs::write(dir.path().join("blob.bin"), blob).unwrap();
    dir
}

fn typos_findings(binary: &Path, dir: &Path, args: &[&str]) -> BTreeSet<(String, usize, String)> {
    let output = Command::new(binary)
        .args(["--format", "json"])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter(|message| message["type"] == "typo")
        .map(|message| {
            let path = message["path"].as_str().unwrap().replace('\\', "/");
            (
                path.strip_prefix("./").unwrap_or(&path).to_owned(),
                usize::try_from(message["line_num"].as_u64().unwrap_or(0)).unwrap(),
                message["typo"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

#[test]
fn rasp_spell_applies_the_typos_config() {
    let dir = configured();
    let the = misspelled(&["t", "eh"]);
    let addition = misspelled(&["add", "ittion"]);
    let basically = misspelled(&["basic", "ly"]);
    let expected: BTreeSet<(String, usize, String)> = [
        ("README.md".to_owned(), 1, addition.clone()),
        ("README.md".to_owned(), 1, the.clone()),
        ("notes.txt".to_owned(), 1, basically),
        (format!("{addition}.txt"), 0, addition),
    ]
    .into_iter()
    .collect();
    assert_eq!(rasp_findings(dir.path(), &[]), expected);
    let hidden: BTreeSet<_> = [(".hidden/notes.txt".to_owned(), 1, the)].into();
    assert_eq!(
        rasp_findings(dir.path(), &[".hidden/notes.txt"]),
        hidden,
        "a hidden file named on the command line is still checked"
    );
}

#[test]
fn rasp_spell_reads_the_typos_table_in_pyproject() {
    let the = misspelled(&["t", "eh"]);
    let dir = project(&[
        (
            "pyproject.toml",
            format!(
                "[project]\nname = \"demo\"\n\n[tool.typos.default.extend-words]\n{the} = \"{the}\"\n"
            ),
        ),
        ("app.py", format!("print(\"{the}\")\n")),
    ]);
    assert_eq!(rasp_findings(dir.path(), &[]), BTreeSet::new());
}

#[test]
fn rasp_spell_matches_typos() {
    let Some(binary) = official() else {
        return;
    };
    let the = misspelled(&["t", "eh"]);
    let plain = project(&[
        (
            "src/main.rs",
            format!("fn main() {{\n    let {the} = 1;\n}}\n"),
        ),
        (".github/CODEOWNERS", format!("# {the}\n")),
        ("package-lock.json", format!("{{\"{the}\": 1}}\n")),
    ]);
    let allowlist = project(&[
        (".gitignore", "*\n!*.*\n!*/\n.private.txt\n".to_owned()),
        ("a.txt", format!("{the}\n")),
        (".settings.yml", format!("a: {the}\n")),
        (".private.txt", format!("{the}\n")),
        (".config/notes.txt", format!("{the}\n")),
        ("docs/.gitignore", ".*\n!.kept.md\n".to_owned()),
        ("docs/.kept.md", format!("{the}\n")),
        ("docs/.draft.md", format!("{the}\n")),
    ]);
    for dir in [configured(), plain, allowlist] {
        let expected = typos_findings(&binary, dir.path(), &[]);
        assert!(!expected.is_empty(), "the fixture has typos");
        assert_eq!(rasp_findings(dir.path(), &[]), expected);
    }
    let edges = edge_cases();
    for args in [&[][..], &["pkg"], &["vendor"], &["blob.bin"]] {
        assert_eq!(
            rasp_findings(edges.path(), args),
            typos_findings(&binary, edges.path(), args),
            "rasp spell {args:?}"
        );
    }
}

#[test]
fn rasp_spell_follows_typos_for_paths_encodings_and_binaries() {
    let dir = edge_cases();
    let the = misspelled(&["t", "eh"]);
    let found = |path: &str| (path.to_owned(), 1, the.clone());
    let expected: BTreeSet<_> = [
        found("app.min.js"),
        ("latin1.txt".to_owned(), 1, misspelled(&["ca", "f"])),
        found("latin1.txt"),
        found("latin1_at.txt"),
        found("pkg/a.txt"),
        found("ui/__snapshots__/view.snap"),
        found("utf16.txt"),
    ]
    .into();
    assert_eq!(rasp_findings(dir.path(), &[]), expected);
    assert_eq!(
        rasp_findings(dir.path(), &["pkg"]),
        BTreeSet::new(),
        "the config next to a path argument applies"
    );
    assert_eq!(
        rasp_findings(dir.path(), &["vendor"]),
        [found("vendor/lib.txt")].into(),
        "extend-exclude does not apply to a directory named on the command line"
    );
    assert_eq!(
        rasp_findings(dir.path(), &["blob.bin"]),
        [found("blob.bin")].into(),
        "a binary file named on the command line is checked"
    );
}

#[test]
#[cfg(target_os = "linux")]
fn rasp_spell_checks_files_whose_names_are_not_utf8() {
    use std::os::unix::ffi::OsStrExt as _;
    let the = misspelled(&["t", "eh"]);
    let dir = project(&[]);
    let name = std::ffi::OsStr::from_bytes(b"notes-\xff.txt");
    std::fs::write(dir.path().join(name), format!("{the}\n")).unwrap();
    let found = rasp_findings(dir.path(), &[]);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(
        found
            .iter()
            .all(|(_, line, word)| *line == 1 && *word == the)
    );
}

fn title(word: &str) -> String {
    let mut chars = word.chars();
    chars
        .next()
        .map_or_default(|first| first.to_uppercase().chain(chars).collect::<String>())
}

fn every_known_word() -> Vec<String> {
    let mut words = BTreeSet::new();
    for (typo, corrections) in typos_dict::WORD.map.entries() {
        _ = words.insert(typo.into_inner());
        words.extend(corrections.iter().copied());
    }
    words
        .into_iter()
        .enumerate()
        .map(|(number, word)| match number % 4 {
            0 => title(word),
            1 => word.to_uppercase(),
            2 => word.replace('k', "\u{212a}"),
            _ => word.to_owned(),
        } + "\n")
        .collect()
}

fn rasp_corrections(dir: &Path) -> BTreeMap<(String, u64), String> {
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["spell", "--format", "json"])
        .current_dir(dir)
        .env_remove("GITHUB_ACTIONS")
        .output()
        .unwrap();
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|diagnostic| {
            let path = diagnostic["path"].as_str().unwrap().to_owned();
            let message = diagnostic["message"].as_str().unwrap().to_owned();
            ((path, diagnostic["line"].as_u64().unwrap()), message)
        })
        .collect()
}

fn typos_corrections(binary: &Path, dir: &Path) -> BTreeMap<(String, u64), String> {
    let output = Command::new(binary)
        .args(["--format", "json"])
        .current_dir(dir)
        .output()
        .unwrap();
    String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
        .filter(|message| message["type"] == "typo")
        .map(|message| {
            let path = message["path"].as_str().unwrap().replace('\\', "/");
            let path = path.strip_prefix("./").unwrap_or(&path).to_owned();
            let corrections: Vec<String> = message["corrections"]
                .as_array()
                .unwrap()
                .iter()
                .map(|word| format!("`{}`", word.as_str().unwrap()))
                .collect();
            (
                (path, message["line_num"].as_u64().unwrap()),
                format!(
                    "`{}` should be {}",
                    message["typo"].as_str().unwrap(),
                    corrections.join(", ")
                ),
            )
        })
        .collect()
}

#[test]
fn every_word_of_the_dictionary_gets_the_corrections_typos_gives() {
    let Some(binary) = official() else {
        return;
    };
    let words = every_known_word();
    let locales = ["en-us", "en-gb", "en-ca", "en-au"];
    let mut config = "[default.extend-words]\ncolor = \"hue\"\n".to_owned();
    let mut files = vec![("words.txt".to_owned(), words.concat())];
    for (number, locale) in locales.into_iter().enumerate() {
        config.extend([format!(
            "\n[type.{locale}]\nextend-glob = [\"*.{locale}\"]\nlocale = \"{locale}\"\n\n[type.{locale}.extend-words]\ncenter = \"middle\"\n"
        )]);
        let share = words.iter().skip(number).step_by(locales.len());
        files.push((format!("notes/words.{locale}"), share.cloned().collect()));
    }
    files.push(("_typos.toml".to_owned(), config));
    let files: Vec<_> = files
        .iter()
        .map(|(path, text)| (path.as_str(), text.clone()))
        .collect();
    let dir = project(&files);
    let expected = typos_corrections(&binary, dir.path());
    assert!(expected.len() > 180_000, "typos reads every word");
    let found = rasp_corrections(dir.path());
    let differing: Vec<_> = expected
        .iter()
        .map(|(place, message)| (place, message, found.get(place)))
        .filter(|(_, message, found)| *found != Some(*message))
        .take(5)
        .collect();
    assert_eq!(differing, Vec::new());
    assert_eq!(found.len(), expected.len());
}

fn walked(config: &str) -> tempfile::TempDir {
    let the = misspelled(&["t", "eh"]);
    let dir = project(&[
        ("_typos.toml", format!("[files]\n{config}\n")),
        (
            ".gitignore",
            ".*\n!.kept/\n!.kept.txt\n!.gitignore\nignored.txt\n".to_owned(),
        ),
        (".ignore", "dotted.txt\n".to_owned()),
    ]);
    for file in [
        "plain.txt",
        "ignored.txt",
        "dotted.txt",
        ".kept.txt",
        ".kept/notes.txt",
        ".hidden/notes.txt",
        ".hidden.txt",
        "sub/ignored.txt",
        "sub/plain.txt",
    ] {
        let path = dir.path().join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, format!("{the}\n")).unwrap();
    }
    dir
}

fn paths(findings: BTreeSet<(String, usize, String)>) -> BTreeSet<String> {
    findings.into_iter().map(|(path, _, _)| path).collect()
}

#[test]
fn rasp_spell_walks_by_the_files_table_of_typos() {
    let default = ["plain.txt", ".kept.txt", ".kept/notes.txt", "sub/plain.txt"];
    let hidden = [".hidden.txt", ".hidden/notes.txt"];
    let cases: [(&str, &[&str]); 6] = [
        ("", &[]),
        ("ignore-hidden = false", &[]),
        ("ignore-vcs = false", &["ignored.txt", "sub/ignored.txt"]),
        ("ignore-dot = false", &["dotted.txt"]),
        (
            "ignore-files = false",
            &["ignored.txt", "sub/ignored.txt", "dotted.txt"],
        ),
        (
            "ignore-vcs = false\nignore-hidden = false",
            &["ignored.txt", "sub/ignored.txt", hidden[0], hidden[1]],
        ),
    ];
    for (config, more) in cases {
        let dir = walked(config);
        let mut expected: BTreeSet<String> = more.iter().map(|&path| path.to_owned()).collect();
        let kept_by_git =
            !config.contains("ignore-vcs = false") && !config.contains("ignore-files");
        expected.extend(
            default
                .iter()
                .filter(|path| {
                    kept_by_git || config.contains("hidden = false") || !path.starts_with('.')
                })
                .map(|&path| path.to_owned()),
        );
        assert_eq!(paths(rasp_findings(dir.path(), &[])), expected, "{config}");
        if let Some(binary) = official() {
            assert_eq!(
                paths(typos_findings(&binary, dir.path(), &[])),
                expected,
                "{config}"
            );
        }
    }
}
