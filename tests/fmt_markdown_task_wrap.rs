#![cfg(feature = "js")]

use std::path::Path;
use std::process::Command;

const NAME: &str = "guide.md";

const CASES: &[(&str, &str, &str)] = &[
    (
        "{\"proseWrap\":\"always\",\"printWidth\":30}",
        "- [ ] aaaa bbbb cccc dddd eeee\n      <!-- ffff gggg hhhh -->\n",
        "- [ ] aaaa bbbb cccc dddd eeee\n      <!-- ffff gggg hhhh -->\n",
    ),
    (
        "{\"proseWrap\":\"always\",\"printWidth\":30}",
        "- [ ] aaaa bbbb cccc dddd eeee <b>ffff</b>\n",
        "- [ ] aaaa bbbb cccc dddd eeee\n      <b>ffff</b>\n",
    ),
    (
        "{\"proseWrap\":\"always\",\"printWidth\":30}",
        "- [ ] aaaa bbbb cccc eeeeee - ffff gggg\n",
        "- [ ] aaaa bbbb cccc eeeeee -\n      ffff gggg\n",
    ),
    (
        "{}",
        "- [ ] aaaa bbbb  \n      <!-- cccc -->\n",
        "- [ ] aaaa bbbb  \n      <!-- cccc -->\n",
    ),
    (
        "{}",
        "- [x] aaaa bbbb *cccc\n      <!-- dddd --> eeee*\n",
        "- [x] aaaa bbbb _cccc\n      <!-- dddd --> eeee_\n",
    ),
    (
        "{}",
        "- [ ] aaaa\n      | bbbb |\n      | ---- |\n",
        "- [ ] aaaa\n      | bbbb |\n      | ---- |\n",
    ),
    ("{}", "- [ ] aaaa\n      - bbbb\n", "- [ ] aaaa - bbbb\n"),
    (
        "{\"proseWrap\":\"always\",\"printWidth\":30}",
        "1. [ ] aaaa bbbb cccc dddd eee # ffff\n",
        "1. [ ] aaaa bbbb cccc dddd\n       eee # ffff\n",
    ),
    (
        "{\"proseWrap\":\"never\"}",
        "- [ ] aaaa\n      <!-- bbbb -->\n",
        "- [ ] aaaa <!-- bbbb -->\n",
    ),
    (
        "{\"proseWrap\":\"always\",\"printWidth\":30}",
        "- [ ] aaaa bbbb cccc dddd eeee ::: ffff gggg\n",
        "- [ ] aaaa bbbb cccc dddd\n      eeee ::: ffff gggg\n",
    ),
];

fn rasp(root: &Path) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "--no-cache", NAME])
        .current_dir(root)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    std::fs::read_to_string(root.join(NAME)).unwrap()
}

fn assert_formats(config: &str, source: &str, expected: &str) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir_all(root.join(".git")).unwrap();
    std::fs::write(root.join(".prettierrc"), config).unwrap();
    std::fs::write(root.join(NAME), source).unwrap();
    assert_eq!(rasp(root), expected, "{source}");
    assert_eq!(rasp(root), expected, "second run of {source}");
}

#[test]
fn a_task_line_breaks_before_any_word_that_cannot_open_a_block() {
    for (config, source, expected) in CASES {
        assert_formats(config, source, expected);
    }
}
