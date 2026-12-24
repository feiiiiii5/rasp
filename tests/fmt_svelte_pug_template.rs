#![cfg(all(feature = "markup", feature = "js"))]

use std::path::Path;
use std::process::Command;

fn rasp(dir: &Path, text: &str) -> String {
    let path = dir.join("a.svelte");
    std::fs::write(&path, text).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "."])
        .current_dir(dir)
        .env("NO_COLOR", "1")
        .env("RASP_NO_CACHE", "1")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    std::fs::read_to_string(&path).unwrap()
}

fn check(source: &str, expected: &str) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".git")).unwrap();
    assert_eq!(rasp(dir.path(), source), expected);
    assert_eq!(rasp(dir.path(), expected), expected, "second run");
}

#[test]
fn a_pug_template_keeps_its_lines() {
    let source = r#"<template lang="pug">
  p Hey
    | you

  a(href="x")   text {name}
	span "it's"
</template>
"#;
    check(source, source);
    check(
        "<template   type='text/pug'  >\n\n  ul\n    li a\n    li b\n\n</template>\n",
        "<template type=\"text/pug\">\n\n  ul\n    li a\n    li b\n\n</template>\n",
    );
}

#[test]
fn a_nested_pug_template_keeps_its_lines_and_the_markup_around_it_is_formatted() {
    check(
        "<div>  <template lang=\"pug\">\n    p Hey\n      | you\n  </template></div>\n<p   >a</p>\n",
        "<div>\n  <template lang=\"pug\">\n    p Hey\n      | you\n  </template>\n</div>\n<p>a</p>\n",
    );
}

#[test]
fn a_template_in_another_language_is_formatted() {
    check(
        "<template lang=\"html\">\n<p   >a</p>\n</template>\n<template lang=\"pug\"></template>\n",
        "<template lang=\"html\">\n  <p>a</p>\n</template>\n<template lang=\"pug\"></template>\n",
    );
}
