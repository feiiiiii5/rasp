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
    let locked = root.join("locked.txt");
    std::fs::write(&locked, WITH_SPACES).unwrap();
    let mut permissions = std::fs::metadata(&locked).unwrap().permissions();
    permissions.set_readonly(true);
    std::fs::set_permissions(&locked, permissions).unwrap();
    if std::fs::OpenOptions::new()
        .write(true)
        .open(&locked)
        .is_ok()
    {
        return;
    }
    std::fs::write(root.join("plain.txt"), WITH_SPACES).unwrap();
    for run in ["cold", "warm"] {
        let output = fix(&root, &cache);
        let said = String::from_utf8_lossy(&output.stderr);
        let found = String::from_utf8_lossy(&output.stdout);
        assert_eq!(output.status.code(), Some(2), "{run}: {said}{found}");
        assert!(
            said.contains("cannot write") && said.contains("locked.txt"),
            "{run}: {said}"
        );
        assert!(!said.contains("plain.txt"), "{run}: {said}");
        assert!(found.contains("locked.txt"), "{run}: {found}");
        assert_eq!(std::fs::read_to_string(&locked).unwrap(), WITH_SPACES);
        assert_eq!(
            std::fs::read_to_string(root.join("plain.txt")).unwrap(),
            "text\n"
        );
    }
}
