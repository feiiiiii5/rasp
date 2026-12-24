#![cfg(all(feature = "markup", feature = "js"))]

use std::path::Path;
use std::process::Command;

const PAGE: &str = "<p>
  One <b>two</b> three
</p>
<p>(<b>aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa</b><b>bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb</b>)</p>
";

const JSX: &str = "<p>
  One <b>two</b> three
</p>
<p>
  (<b>aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa</b>
  <b>bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb</b>)
</p>
";

const HTML: &str = "<p>One <b>two</b> three</p>
<p>
  (<b>aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa</b
  ><b>bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb</b>)
</p>
";

fn mode(files: &[(&str, &str)]) -> &'static str {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".git")).unwrap();
    let page = "site/src/pages/index.astro";
    for (name, text) in files.iter().copied().chain([(page, PAGE)]) {
        let path = dir.path().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let first = run(dir.path(), page);
    assert_eq!(
        run(dir.path(), page),
        first,
        "a second run changed the page"
    );
    match first.as_str() {
        JSX => "jsx",
        HTML => "html",
        other => panic!("unexpected layout:\n{other}"),
    }
}

fn run(root: &Path, page: &str) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .arg("fmt")
        .current_dir(root)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    std::fs::read_to_string(root.join(page)).unwrap()
}

#[test]
fn the_astro_version_decides_which_line_breaks_are_spaces() {
    let manifest = "site/package.json";
    for (files, expected) in [
        (vec![], "jsx"),
        (
            vec![(manifest, r#"{"dependencies":{"astro":"^7.0.0"}}"#)],
            "jsx",
        ),
        (
            vec![(manifest, r#"{"dependencies":{"astro":"^6.4.1"}}"#)],
            "html",
        ),
        (
            vec![(manifest, r#"{"devDependencies":{"astro":"5.13.10"}}"#)],
            "html",
        ),
        (
            vec![(manifest, r#"{"dependencies":{"astro":"^2.5.0"}}"#)],
            "html",
        ),
        (
            vec![(
                manifest,
                r#"{"peerDependencies":{"astro":"^5.0.0 || ^6.0.0"}}"#,
            )],
            "html",
        ),
        (
            vec![(manifest, r#"{"peerDependencies":{"astro":">=5"}}"#)],
            "jsx",
        ),
        (
            vec![("package.json", r#"{"dependencies":{"astro":"^6.0.0"}}"#)],
            "html",
        ),
        (
            vec![(manifest, r#"{"dependencies":{"astro":">=4 <5"}}"#)],
            "html",
        ),
        (
            vec![(manifest, r#"{"dependencies":{"astro":">=4 <7.0.0"}}"#)],
            "html",
        ),
        (
            vec![(manifest, r#"{"dependencies":{"astro":">=4 <=7.1"}}"#)],
            "jsx",
        ),
        (
            vec![(manifest, r#"{"dependencies":{"astro":"4.0.0 - 6.2.0"}}"#)],
            "html",
        ),
        (
            vec![(manifest, r#"{"dependencies":{"astro":"npm:astro@^4.0.0"}}"#)],
            "html",
        ),
        (
            vec![(manifest, r#"{"dependencies":{"astro":"latest"}}"#)],
            "jsx",
        ),
        (
            vec![
                (manifest, r#"{"dependencies":{"astro":"latest"}}"#),
                ("package.json", r#"{"dependencies":{"astro":"^4.0.0"}}"#),
            ],
            "jsx",
        ),
        (
            vec![
                (manifest, r#"{"dependencies":{"astro":"catalog:"}}"#),
                (
                    "pnpm-workspace.yaml",
                    "packages: [site]\ncatalog:\n  astro: ^5.1.0\n",
                ),
            ],
            "html",
        ),
        (
            vec![
                (manifest, r#"{"dependencies":{"astro":"catalog:web"}}"#),
                (
                    "package.json",
                    r#"{"workspaces":{"packages":["site"],"catalogs":{"web":{"astro":"6.1.0"}}}}"#,
                ),
            ],
            "html",
        ),
    ] {
        assert_eq!(mode(&files), expected, "{files:?}");
    }
}

#[test]
fn compress_html_in_the_astro_config_wins_over_the_version() {
    let import = "import { defineConfig } from 'astro/config';\nimport mdx from '@astrojs/mdx';\n";
    for (version, body, expected) in [
        (
            "7.4.0",
            "export default defineConfig({ compressHTML: true, integrations: [mdx()] });",
            "html",
        ),
        (
            "7.4.0",
            "export default defineConfig({ compressHTML: false });",
            "html",
        ),
        (
            "7.4.0",
            "const config = { compressHTML: true };\nexport default config;",
            "html",
        ),
        (
            "7.4.0",
            "export default defineConfig({ site: 'https://example.com' });",
            "jsx",
        ),
        (
            "6.0.0",
            "export default defineConfig({ compressHTML: 'jsx' });",
            "jsx",
        ),
        (
            "6.0.0",
            "export default defineConfig({ site: 'https://example.com' });",
            "html",
        ),
    ] {
        let manifest = format!(r#"{{"dependencies":{{"astro":"{version}"}}}}"#);
        let files = [
            ("site/package.json", manifest.as_str()),
            ("site/astro.config.mjs", &format!("{import}{body}\n")),
        ];
        assert_eq!(mode(&files), expected, "{version} {body}");
    }
}

#[test]
fn the_formatter_option_wins_over_the_project() {
    let manifest = (
        "site/package.json",
        r#"{"dependencies":{"astro":"^6.0.0"}}"#,
    );
    for (option, expected) in [("\"jsx\"", "jsx"), ("\"html\"", "html"), ("true", "html")] {
        let config = format!("{{\"astroCompressHTML\": {option}}}");
        assert_eq!(
            mode(&[manifest, (".prettierrc", &config)]),
            expected,
            "{option}"
        );
    }
    let newer = (
        "site/package.json",
        r#"{"dependencies":{"astro":"^7.0.0"}}"#,
    );
    assert_eq!(
        mode(&[newer, (".prettierrc", "{\"astroCompressHTML\": false}")]),
        "html"
    );
}

#[test]
fn a_common_js_config_counts() {
    assert_eq!(
        mode(&[
            (
                "site/package.json",
                r#"{"dependencies":{"astro":"^7.0.0"}}"#
            ),
            (
                "site/astro.config.cjs",
                "module.exports = { compressHTML: true };"
            ),
        ]),
        "html"
    );
}

#[test]
fn a_changed_version_reaches_a_page_that_was_formatted_before() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir_all(root.join(".git")).unwrap();
    std::fs::write(root.join("a.astro"), PAGE).unwrap();
    for (version, expected) in [("^7.0.0", JSX), ("^6.0.0", HTML)] {
        std::fs::write(
            root.join("package.json"),
            format!(r#"{{"dependencies":{{"astro":"{version}"}}}}"#),
        )
        .unwrap();
        std::fs::write(root.join("a.astro"), PAGE).unwrap();
        assert_eq!(run(root, "a.astro"), expected);
        assert_eq!(run(root, "a.astro"), expected);
    }
}
