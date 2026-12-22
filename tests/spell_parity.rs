use std::collections::BTreeSet;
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
    for dir in [configured(), plain] {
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
