#![cfg(all(feature = "markup", feature = "js"))]

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn official(env: &str, name: &str) -> Option<PathBuf> {
    if let Some(path) = std::env::var_os(env) {
        return Some(PathBuf::from(path));
    }
    assert!(
        std::env::var_os("CI").is_none(),
        "{env} must point at the official {name} in CI"
    );
    None
}

fn prettier() -> Option<(PathBuf, PathBuf)> {
    Some((
        official("RASP_PARITY_PRETTIER", "prettier binary")?,
        official(
            "RASP_PARITY_PRETTIER_SVELTE",
            "prettier-plugin-svelte plugin.js",
        )?,
    ))
}

fn fixtures() -> Vec<(String, String)> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/svelte");
    let mut found: Vec<(String, String)> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            (name, std::fs::read_to_string(&path).unwrap())
        })
        .collect();
    found.sort();
    assert!(found.len() >= 4, "fixtures");
    found
}

fn project(files: &[(String, String)]) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    _ = Command::new("git")
        .args(["init", "-q"])
        .current_dir(&root)
        .status()
        .unwrap();
    for (rel, text) in files {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    (dir, root)
}

fn official_format(prettier: &(PathBuf, PathBuf), root: &Path, rel: &str, text: &str) -> String {
    let mut child = Command::new(&prettier.0)
        .arg("--plugin")
        .arg(&prettier.1)
        .arg("--stdin-filepath")
        .arg(rel)
        .current_dir(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(text.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "prettier failed on {rel}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

fn compare(config: Option<(&str, &str)>) {
    let Some(prettier) = prettier() else {
        return;
    };
    let mut files = fixtures();
    let components: Vec<String> = files.iter().map(|(name, _)| name.clone()).collect();
    if let Some((name, text)) = config {
        files.push((name.to_owned(), text.to_owned()));
    }
    let (_dir, root) = project(&files);
    rasp_fmt(&root);
    let (_expected_dir, expected_root) = project(&files);
    let mut formatted = Vec::new();
    for (rel, original) in files.iter().filter(|(rel, _)| components.contains(rel)) {
        let expected = official_format(&prettier, &expected_root, rel, original);
        let got = std::fs::read_to_string(root.join(rel)).unwrap();
        assert_eq!(got, expected, "{rel} differs from prettier-plugin-svelte");
        let again = official_format(&prettier, &expected_root, rel, &got);
        assert_eq!(again, got, "{rel} is stable under prettier");
        formatted.push((rel, got));
    }
    rasp_fmt(&root);
    for (rel, got) in formatted {
        let twice = std::fs::read_to_string(root.join(rel)).unwrap();
        assert_eq!(twice, got, "{rel} changes on a second rasp fmt");
    }
}

fn rasp_fmt(root: &Path) {
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "."])
        .current_dir(root)
        .env_remove("GITHUB_ACTIONS")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "rasp fmt failed: {}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn components_match_prettier_plugin_svelte() {
    compare(None);
}

#[test]
fn prettier_config_options_apply_to_svelte() {
    compare(Some((
        ".prettierrc",
        "svelteIndentScriptAndStyle: false\nuseTabs: true\nsingleQuote: true\nprintWidth: 100\n",
    )));
}

#[test]
fn rasp_toml_turns_off_svelte_script_indentation() {
    let (_dir, root) = project(&[
        (
            "rasp.toml".to_owned(),
            "[fmt]\nsvelte_indent_script_and_style = false\n".to_owned(),
        ),
        (
            "A.svelte".to_owned(),
            "<script>\n  let a = 1;\n</script>\n\n<p>{a}</p>\n".to_owned(),
        ),
    ]);
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "."])
        .current_dir(&root)
        .output()
        .unwrap();
    assert!(output.status.success(), "rasp fmt");
    assert_eq!(
        std::fs::read_to_string(root.join("A.svelte")).unwrap(),
        "<script>\nlet a = 1;\n</script>\n\n<p>{a}</p>\n",
        "dedented"
    );
}
