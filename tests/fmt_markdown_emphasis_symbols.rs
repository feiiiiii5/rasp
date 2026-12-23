use std::process::Command;

fn formatted(source: &str) -> String {
    let project = tempfile::tempdir().unwrap();
    let path = project.path().join("a.md");
    std::fs::write(&path, source).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "--no-cache", "a.md"])
        .current_dir(project.path())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    std::fs::read_to_string(&path).unwrap()
}

#[test]
fn emphasis_beside_a_symbol_keeps_its_stars() {
    for source in [
        "*a*™ b\n",
        "*a*© b\n",
        "*a*🎉\n",
        "→*a* b\n",
        "*a*→ b\n",
        "b €*a*\n",
        "a：***｜b：***｜c\n",
    ] {
        assert_eq!(formatted(source), source, "{source:?}");
    }
}

#[test]
fn emphasis_beside_punctuation_still_gets_underscores() {
    for (source, expected) in [
        ("*a*。b\n", "_a_。b\n"),
        ("*a*« b\n", "_a_« b\n"),
        ("*a*+b\n", "_a_+b\n"),
        ("(*a*) b\n", "(_a_) b\n"),
        ("*a* 🎉\n", "_a_ 🎉\n"),
    ] {
        assert_eq!(formatted(source), expected, "{source:?}");
    }
}

#[test]
fn stars_that_a_letter_keeps_literal_do_not_join_the_emphasis() {
    for source in [
        "a **_x_**b\n",
        "a **_index.html_**을 만든다\n",
        "a**_x_** b\n",
        "a **y _x_**b\n",
        "a**_x_ y** b\n",
    ] {
        assert_eq!(formatted(source), source, "{source:?}");
    }
}

#[test]
fn emphasis_inside_strong_beside_a_word_gets_stars() {
    for (source, expected) in [
        ("a**y _x_ z**b\n", "a**y *x* z**b\n"),
        ("**y *x***b\n", "**y *x***b\n"),
        ("a***x* y** b\n", "a***x* y** b\n"),
    ] {
        assert_eq!(formatted(source), expected, "{source:?}");
    }
}
