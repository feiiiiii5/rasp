use std::path::Path;
use std::process::Command;

fn check_fix(dir: &Path) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["check", "--fix", "--format", "compact"])
        .current_dir(dir)
        .env("NO_COLOR", "1")
        .env("RASP_NO_CACHE", "1")
        .env_remove("GITHUB_ACTIONS")
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn spaces_at_the_end_of_a_line_in_patches_and_tables_are_kept() {
    let dir = tempfile::tempdir().unwrap();
    let patch = "--- a/f\r\n+++ b/f\n@@ -1,4 +1,4 @@\n one\n \n-two\n+two  \n three\n\n";
    let files = [
        ("a.patch", patch),
        ("b.DIFF", patch),
        ("c.tsv", "a\tb\tc\n1\t2\t\n"),
        ("d.csv", "a,b\n1,x \n"),
    ];
    std::fs::write(dir.path().join("rasp.toml"), "preset = \"strict\"\n").unwrap();
    for (name, text) in files {
        std::fs::write(dir.path().join(name), text).unwrap();
    }
    std::fs::write(dir.path().join("e.txt"), "a  \n").unwrap();
    let out = check_fix(dir.path());
    for (name, text) in files {
        let after = std::fs::read_to_string(dir.path().join(name)).unwrap();
        assert_eq!(after, text, "{name}: {out}");
        assert!(!out.contains(name), "{out}");
    }
    let prose = std::fs::read_to_string(dir.path().join("e.txt")).unwrap();
    assert_eq!(prose, "a\n");
}
