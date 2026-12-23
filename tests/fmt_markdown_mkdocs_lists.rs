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
        (
            "zensical.toml",
            "[project]\nsite_name = \"Demo\"\n",
            "docs/page.md",
        ),
        (
            "zensical.toml",
            "[project]\ndocs_dir = \"pages\"\n",
            "pages/guide/page.md",
        ),
        ("zensical.toml", "docs_dir = \"text\"\n", "text/page.md"),
        ("mkdocs.de.yml", "docs_dir: docs/de\n", "docs/de/page.md"),
        ("zensical-fr.yaml", "docs_dir: docs/fr\n", "docs/fr/page.md"),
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
fn every_config_of_a_site_in_several_languages_names_its_pages() {
    let configs = [
        ("mkdocs.de.yml", "docs_dir: pages/de\n"),
        ("mkdocs.yml", "docs_dir: pages/en\n"),
        ("mkdocs.json", "{\"docs_dir\": \"other\"}\n"),
    ];
    for (page, expected) in [
        ("pages/de/page.md", "- one\n    - two\n"),
        ("pages/en/page.md", "- one\n    - two\n"),
        ("other/page.md", "- one\n  - two\n"),
    ] {
        let mut files = configs.to_vec();
        files.push((page, "* one\n    * two\n"));
        assert_eq!(format(&files, page), expected, "{page}");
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

#[test]
fn a_block_of_python_markdown_in_a_list_needs_no_site_config() {
    let page = "1. first:\n\n    === \"Linux\"\n\n        ```sh\n        ls\n        ```\n\n    text\n\n2. second\n    - inner\n\n    !!! note\n\n        Text of the note.\n";
    assert_eq!(format(&[("docs/page.md", page)], "docs/page.md"), page);
    for ending in ["\r\n", "\n"] {
        let page = format!("\u{feff}{}", page.replace('\n', ending).trim_end());
        let printed = format(&[("docs/page.md", &page)], "docs/page.md");
        assert!(printed.contains("\n    === \"Linux\""), "{printed:?}");
        assert!(
            printed.contains("\n        Text of the note."),
            "{printed:?}"
        );
    }
}

#[test]
fn a_block_in_a_quoted_list_or_under_its_item_line_needs_no_site_config() {
    for page in [
        "> - step\n>\n>     !!! note\n>         text\n>\n>     - inner\n",
        "- step\n    !!! note\n        text\n\n    - inner\n",
    ] {
        let printed = format(&[("docs/page.md", page)], "docs/page.md");
        assert!(printed.contains("    - inner"), "{printed:?}");
        assert!(printed.contains("        text"), "{printed:?}");
    }
    let fence = "```md\n- step\n\n    !!! note\n        text\n```\n";
    assert_eq!(format(&[("README.md", fence)], "README.md"), fence);
}

#[test]
fn a_block_shown_as_code_does_not_change_the_lists_of_the_page() {
    for code in [
        "```text\n- step\n\n    !!! note\n        text\n```\n",
        "- step\n\n  ````text\n      !!! note\n          text\n  ```\n      ??? tip\n          text\n  ````\n",
        "Text:\n\n    !!! note\n        text\n",
        "- step\n\nText:\n\n    !!! note\n        text\n",
        "<!--\n- step\n\n    !!! note\n        text\n-->\n",
        "<div>\n- step\n    !!! note\n        text\n</div>\n",
        "- step\n\n          !!! note\n              text\n",
    ] {
        let page = format!("- one\n  - two\n\n# Title\n\n{code}");
        assert_eq!(format(&[("README.md", &page)], "README.md"), page);
    }
}

#[test]
fn code_blocks_of_a_site_page_keep_the_width_of_their_language() {
    let page = "- one

    ```css
    a {
      color: red;
    }
    ```

```json
{
  \"a\": [1, 2]
}
```

```graphql
{
  user {
    name
  }
}
```
";
    let files = [("mkdocs.yml", "site_name: A\n"), ("docs/a.md", page)];
    assert_eq!(format(&files, "docs/a.md"), page);
    assert_eq!(
        format(
            &[files[0], files[1], (".prettierrc", "tabWidth: 4\n")],
            "docs/a.md"
        ),
        page.replace("  color", "    color")
            .replace("  \"a\"", "    \"a\"")
            .replace("    name", "        name")
            .replace("\n  user", "\n    user")
            .replace("\n  }\n}", "\n    }\n}")
    );
}
