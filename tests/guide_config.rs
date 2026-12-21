use std::path::{Path, PathBuf};
use std::process::Command;

use regex::Regex;

const PAGE: &str = "site/src/pages/docs/maintaining-config.astro";
const EXAMPLES: &str = "tests/fixtures/docs";

const FILES_ON_THE_PAGE: &[&str] = &[
    "config-start/files/.prettierrc",
    "config-start/files/pyproject.toml",
    "config-migrate/files/.eslintrc.json",
    "config-migrate/files/pyproject.toml",
    "config-monorepo/files/rasp.toml",
    "config-package/files/packages/web/rasp.toml",
    "config-doctor/files/rasp.toml",
];

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn text(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap().replace("\r\n", "\n")
}

fn page() -> String {
    text(&root().join(PAGE))
}

fn rasp_toml_blocks(page: &str) -> Vec<(String, String)> {
    let block =
        Regex::new(r#"(?s)<pre\s+data-title="([^"]*rasp\.toml)"\s*><code>\{`(.*?)`\}</code>"#)
            .unwrap();
    block
        .captures_iter(page)
        .map(|found| {
            (
                found[1].to_owned(),
                found[2].replace("\\`", "`").replace("\\$", "$"),
            )
        })
        .collect()
}

fn rasp(dir: &Path, args: &[&str]) -> (Option<i32>, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(args)
        .current_dir(dir)
        .env("NO_COLOR", "1")
        .env("RASP_NO_CACHE", "1")
        .env("GIT_CEILING_DIRECTORIES", dir.parent().unwrap())
        .env_remove("CI")
        .env_remove("GITHUB_ACTIONS")
        .output()
        .unwrap();
    (
        out.status.code(),
        format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ),
    )
}

#[test]
fn every_output_on_the_page_is_a_docs_example_the_binary_reproduces() {
    let page = page();
    assert!(
        !page.contains("$ rasp"),
        "{PAGE} shows command output inline; put it in {EXAMPLES} and import its output.txt"
    );
    let import = Regex::new(r"tests/fixtures/docs/([a-z0-9-]+)/output\.txt\?raw").unwrap();
    let imported: Vec<String> = import
        .captures_iter(&page)
        .map(|found| found[1].to_owned())
        .collect();
    assert_eq!(imported.len(), 6, "{imported:?}");
    for name in &imported {
        let folder = root().join(EXAMPLES).join(name);
        assert!(folder.join("example.toml").is_file(), "{name}");
        assert!(folder.join("output.txt").is_file(), "{name}");
    }
}

#[test]
fn the_files_beside_each_example_are_the_files_it_ran() {
    let page = page();
    for file in FILES_ON_THE_PAGE {
        let shown = text(&root().join(EXAMPLES).join(file));
        assert!(
            page.contains(shown.trim_end()),
            "{PAGE} does not show {EXAMPLES}/{file} as it is"
        );
    }
}

#[test]
fn every_rasp_toml_on_the_page_passes_the_schema_and_rasp_check() {
    let blocks = rasp_toml_blocks(&page());
    assert_eq!(blocks.len(), 10, "{blocks:#?}");
    for (title, text) in blocks {
        let temp = tempfile::tempdir().unwrap();
        let dir: PathBuf = temp.path().join("shop");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("package.json"), "{ \"name\": \"shop\" }\n").unwrap();
        std::fs::write(dir.join("rasp.toml"), format!("{text}\n")).unwrap();
        let (code, out) = rasp(&dir, &["check"]);
        assert_eq!(code, Some(0), "{title}:\n{text}\n{out}");
        let (code, out) = rasp(&dir, &["schema", "validate", "rasp.toml"]);
        assert_eq!(code, Some(0), "{title}:\n{text}\n{out}");
    }
}
