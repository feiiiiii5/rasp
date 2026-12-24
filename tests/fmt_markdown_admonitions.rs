#![cfg(feature = "js")]

use std::path::Path;
use std::process::Command;

fn format(text: &str, config: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".git")).unwrap();
    std::fs::write(dir.path().join("page.md"), text).unwrap();
    std::fs::write(dir.path().join(".prettierrc"), config).unwrap();
    let first = run(dir.path());
    assert_eq!(run(dir.path()), first, "a second run changed the page");
    first
}

fn run(root: &Path) -> String {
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
    std::fs::read_to_string(root.join("page.md")).unwrap()
}

#[test]
fn admonitions_details_and_tabs_keep_their_indent() {
    for title in [
        "!!! note",
        "!!! warning \"Read *this*\"",
        "!!! danger highlight \"\"",
        "??? tip",
        "???+ example \"Open\"",
        "=== \"Linux\"",
        "/// details | Title",
    ] {
        let page = format!(
            "# Title\n\nText before.\n\n{title}\n    First *line*  \n    second line\n\n    ```py\n    a = 1\n\n\n    b = 2\n    ```\n\nText after.\n"
        );
        assert_eq!(format(&page, "{}"), page);
        assert_eq!(format(&page, "proseWrap: always"), page);
    }
}

#[test]
fn a_list_or_fence_right_under_the_title_stays_a_list_or_fence() {
    let page = "!!! note
    - one
    - two
        - nested

!!! tip \"Run\"
    ```sh
    echo   hello


    echo again
    ```

!!! warning
    !!! note
        Inner text.
";
    assert_eq!(format(page, "{}"), page);
}

#[test]
fn an_admonition_stays_inside_its_list_item() {
    assert_eq!(
        format(
            "* step\n\n    !!! note\n        text\n        more\n\n        last\n",
            "{}"
        ),
        "- step\n\n    !!! note\n        text\n        more\n\n        last\n"
    );
    assert_eq!(
        format("*  step\n\n   !!! note\n       text\n", "{}"),
        "- step\n\n  !!! note\n      text\n"
    );
    let wide = "- step\n\n    !!! note\n        text\n\n        more\n";
    assert_eq!(format(wide, "tabWidth: 4"), wide);
    let quoted = "> !!! note\n>     text\n>     more\n";
    assert_eq!(format(quoted, "{}"), quoted);
}

#[test]
fn a_title_without_an_indented_body_is_a_paragraph() {
    assert_eq!(
        format("!!! really\nloud   text\n!!!\n    more\n", "{}"),
        "!!! really\nloud text\n!!!\nmore\n"
    );
}

#[test]
fn an_admonition_right_below_a_list_item_or_a_quote_stays_outside_of_it() {
    for title in [
        "!!! note",
        "??? tip \"T\"",
        "=== \"Linux\"",
        "/// details | T",
    ] {
        for before in [
            "1. Select it",
            "- one\n- two",
            "- one\n\n  more",
            "> quoted",
        ] {
            assert_eq!(
                format(
                    &format!("{before}\n{title}\n    First\n    second\n\n    third\n\ntext\n"),
                    "{}"
                ),
                format!("{before}\n\n{title}\n    First\n    second\n\n    third\n\ntext\n")
            );
        }
    }
    let list = "- one\n\n!!! note\n    - two\n    - three\n";
    assert_eq!(format(&list.replacen("\n\n", "\n", 1), "{}"), list);
    let quoted = "> - one\n>\n> !!! note\n>     text\n";
    assert_eq!(format(&quoted.replacen(">\n", "", 1), "{}"), quoted);
    let apart = "- one\n\n!!! note\n\n    text\n";
    assert_eq!(format(&apart.replacen("\n\n", "\n", 1), "{}"), apart);
}

#[test]
fn an_admonition_right_below_a_nested_item_stays_in_the_outer_item() {
    let nested = "- one\n    - two\n\n    !!! note\n        text\n";
    assert_eq!(
        format(&nested.replacen("\n\n", "\n", 1), "tabWidth: 4"),
        nested
    );
}

#[test]
fn a_title_below_a_list_item_without_an_indented_body_is_text_of_the_item() {
    assert_eq!(
        format("- one\n!!! really\ntext\n", "{}"),
        "- one\n  !!! really\n  text\n"
    );
    assert_eq!(
        format("1. one\n  !!! note\n      text\n", "{}"),
        "1. one\n   !!! note\n   text\n"
    );
}
