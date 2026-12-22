#![cfg(feature = "js")]

use std::path::Path;
use std::process::Command;

const PAGE: &str = "Intro:

* one
    * two
        * three

        Text of two.

1. first

    ```sh
    ls
    ```

    - inner

> Quote.
> - Name

Text
- tight
";

fn format(files: &[(&str, &str)], page: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".git")).unwrap();
    for (name, text) in files {
        let path = dir.path().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    run(dir.path());
    let first = std::fs::read_to_string(dir.path().join(page)).unwrap();
    run(dir.path());
    assert_eq!(
        std::fs::read_to_string(dir.path().join(page)).unwrap(),
        first,
        "a second run changed the page"
    );
    first
}

fn run(root: &Path) {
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
}

const FOUR_SPACES: &str = "Intro:

- one
    - two
        - three

        Text of two.

1. first

    ```sh
    ls
    ```

    - inner

> Quote.
> - Name

Text
- tight
";

#[test]
fn pages_of_a_mkdocs_site_nest_lists_by_four_spaces() {
    for (config, text, page) in [
        ("mkdocs.yml", "site_name: Demo\n", "docs/guide/page.md"),
        (
            "site/mkdocs.yaml",
            "docs_dir: ./pages\nmarkdown_extensions:\n  - pymdownx.emoji:\n      emoji_index: !!python/name:material.extensions.emoji.twemoji\n",
            "site/pages/page.md",
        ),
    ] {
        assert_eq!(
            format(
                &[
                    (config, text),
                    (page, PAGE),
                    (".prettierrc", "tabWidth: 2\n")
                ],
                page
            ),
            FOUR_SPACES
        );
    }
}

#[test]
fn markdown_outside_the_site_nests_lists_as_prettier_does() {
    assert_eq!(
        format(
            &[
                ("mkdocs.yml", "site_name: Demo\n"),
                ("README.md", "* one\n    * two\n\nText\n- tight\n")
            ],
            "README.md"
        ),
        "- one\n  - two\n\nText\n\n- tight\n"
    );
}
