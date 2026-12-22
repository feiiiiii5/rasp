use std::path::Path;
use std::process::{Command, Output};

const WITH_SPACES: &str = "text  \n";

fn fix(root: &Path, cache: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["check", "--fix"])
        .current_dir(root)
        .env("RASP_CACHE_DIR", cache)
        .output()
        .unwrap()
}

#[test]
fn a_fix_that_cannot_be_saved_is_named_and_the_finding_stays() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("project");
    let cache = dir.path().join("cache");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("linked.txt"), WITH_SPACES).unwrap();
    std::fs::hard_link(root.join("linked.txt"), dir.path().join("other.txt")).unwrap();
    std::fs::write(root.join("plain.txt"), WITH_SPACES).unwrap();
    for run in ["cold", "warm"] {
        let output = fix(&root, &cache);
        let said = String::from_utf8_lossy(&output.stderr);
        let found = String::from_utf8_lossy(&output.stdout);
        assert_eq!(output.status.code(), Some(2), "{run}: {said}{found}");
        assert!(
            said.contains("cannot write") && said.contains("linked.txt"),
            "{run}: {said}"
        );
        assert!(!said.contains("plain.txt"), "{run}: {said}");
        assert!(found.contains("linked.txt"), "{run}: {found}");
        assert_eq!(
            std::fs::read_to_string(root.join("linked.txt")).unwrap(),
            WITH_SPACES
        );
        assert_eq!(
            std::fs::read_to_string(root.join("plain.txt")).unwrap(),
            "text\n"
        );
    }
}
