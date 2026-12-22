use std::process::Command;

fn formatted(text: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    let page = dir.path().join("page.md");
    std::fs::write(&page, text).unwrap();
    let status = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "page.md"])
        .current_dir(dir.path())
        .env("RASP_NO_CACHE", "1")
        .status()
        .unwrap();
    assert!(status.success());
    std::fs::read_to_string(page).unwrap()
}

#[test]
fn the_last_line_of_an_html_block_loses_its_trailing_spaces() {
    for (text, expected) in [
        (
            "<div>\nx  \n</div>   \n\npara\n",
            "<div>\nx  \n</div>\n\npara\n",
        ),
        (
            "- a\n\n  <div>\n  x\n  </div>  \n\n- b\n",
            "- a\n\n  <div>\n  x\n  </div>\n\n- b\n",
        ),
        ("<!-- x -->\t \n\npara\n", "<!-- x -->\n\npara\n"),
        ("> <div>x</div>  \n>\n> y\n", "> <div>x</div>\n>\n> y\n"),
    ] {
        assert_eq!(formatted(text), expected);
        assert_eq!(formatted(expected), expected);
    }
}
