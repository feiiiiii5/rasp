use std::path::Path;
use std::process::{Command, Output};

const TILESET: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<tileset name=\"desert\" tilewidth=\"32\" tileheight=\"32\">\n <image source=\"desert.png\" width=\"265\" height=\"199\"/>\n</tileset>\n";

fn rasp(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(args)
        .current_dir(root)
        .env("RASP_NO_CACHE", "1")
        .env_remove("GITHUB_ACTIONS")
        .output()
        .unwrap()
}

#[test]
fn tilesets_are_not_read_as_typescript() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir_all(root.join(".git")).unwrap();
    std::fs::write(root.join("desert.tsx"), TILESET).unwrap();
    std::fs::write(root.join("app.tsx"), "export const app = <p>desert</p>\n").unwrap();
    let lint = rasp(root, &["lint", "--output-format", "json"]);
    let report: serde_json::Value = serde_json::from_slice(&lint.stdout).unwrap();
    assert_eq!(report["diagnostics"], serde_json::json!([]), "{report}");
    let fmt = rasp(root, &["fmt"]);
    assert!(
        fmt.status.success(),
        "{}{}",
        String::from_utf8_lossy(&fmt.stdout),
        String::from_utf8_lossy(&fmt.stderr)
    );
    assert_eq!(
        std::fs::read_to_string(root.join("desert.tsx")).unwrap(),
        TILESET
    );
    assert_eq!(
        std::fs::read_to_string(root.join("app.tsx")).unwrap(),
        "export const app = <p>desert</p>;\n"
    );
}
