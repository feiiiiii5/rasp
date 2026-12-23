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
            "RASP_PARITY_PRETTIER_ASTRO",
            "prettier-plugin-astro dist/index.js",
        )?,
    ))
}

fn fixtures(dir: &str) -> Vec<(String, String)> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(dir);
    let mut found: Vec<(String, String)> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            (name, std::fs::read_to_string(&path).unwrap())
        })
        .collect();
    found.sort();
    assert!(!found.is_empty(), "fixtures");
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
        std::fs::write(root.join(rel), text).unwrap();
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

fn assert_matches(
    prettier: &(PathBuf, PathBuf),
    files: &[(String, String)],
    rasp_config: (&str, &str),
    prettier_config: &str,
) {
    let mut with_rasp_config = files.to_vec();
    with_rasp_config.push((rasp_config.0.to_owned(), rasp_config.1.to_owned()));
    let (_dir, root) = project(&with_rasp_config);
    rasp_fmt(&root);
    let mut with_prettier_config = files.to_vec();
    with_prettier_config.push((".prettierrc".to_owned(), prettier_config.to_owned()));
    let (_expected_dir, expected_root) = project(&with_prettier_config);
    let mut formatted = Vec::new();
    for (rel, original) in files {
        let expected = official_format(prettier, &expected_root, rel, original);
        let got = std::fs::read_to_string(root.join(rel)).unwrap();
        assert_eq!(
            got, expected,
            "{rel} differs from prettier-plugin-astro with {prettier_config}"
        );
        formatted.push((rel, got));
    }
    rasp_fmt(&root);
    for (rel, got) in formatted {
        let twice = std::fs::read_to_string(root.join(rel)).unwrap();
        assert_eq!(
            twice, got,
            "{rel} changes on a second rasp fmt with {prettier_config}"
        );
    }
}

#[test]
fn pages_match_prettier_plugin_astro() {
    let Some(prettier) = prettier() else {
        return;
    };
    assert_matches(&prettier, &fixtures("astro"), (".prettierrc", "{}"), "{}");
}

#[test]
fn every_compress_html_mode_matches_from_prettierrc_and_rasp_toml() {
    let Some(prettier) = prettier() else {
        return;
    };
    let files = fixtures("astro-every-mode");
    for mode in ["jsx", "html", "none"] {
        let prettierrc = format!("{{\"astroCompressHTML\":\"{mode}\"}}");
        let rasp_toml = format!("[fmt]\nastro_compress_html = \"{mode}\"\n");
        assert_matches(&prettier, &files, (".prettierrc", &prettierrc), &prettierrc);
        assert_matches(&prettier, &files, ("rasp.toml", &rasp_toml), &prettierrc);
    }
}

#[test]
fn shorthand_and_frontmatter_options_match_from_prettierrc_and_rasp_toml() {
    let Some(prettier) = prettier() else {
        return;
    };
    let files = fixtures("astro-every-mode");
    for mode in ["jsx", "html"] {
        for (option, key, value) in [
            ("astroAllowShorthand", "astro_allow_shorthand", true),
            ("astroAllowShorthand", "astro_allow_shorthand", false),
            ("astroSkipFrontmatter", "astro_skip_frontmatter", true),
        ] {
            let prettierrc = format!("{{\"astroCompressHTML\":\"{mode}\",\"{option}\":{value}}}");
            let rasp_toml = format!("[fmt]\nastro_compress_html = \"{mode}\"\n{key} = {value}\n");
            assert_matches(&prettier, &files, (".prettierrc", &prettierrc), &prettierrc);
            assert_matches(&prettier, &files, ("rasp.toml", &rasp_toml), &prettierrc);
        }
    }
}
