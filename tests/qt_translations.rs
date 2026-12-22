use std::path::Path;
use std::process::{Command, Output};

const MESSAGES: &str = "<TS version=\"2.1\" language=\"de\">\n<context>\n    <name>MainWindow</name>\n    <message>\n        <source>Open</source>\n        <translation>Oeffnen</translation>\n    </message>\n</context>\n</TS>\n";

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
fn qt_translations_are_not_read_as_typescript() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir_all(root.join(".git")).unwrap();
    std::fs::create_dir_all(root.join("i18n")).unwrap();
    let files = [
        (
            "i18n/app_de.ts",
            format!("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!DOCTYPE TS>\n{MESSAGES}"),
        ),
        ("i18n/app_fr.ts", format!("<!DOCTYPE TS>{MESSAGES}")),
        ("i18n/app.ts", "export const app = 1\n".to_owned()),
    ];
    for (rel, text) in &files {
        std::fs::write(root.join(rel), text).unwrap();
    }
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
    for (rel, text) in &files[..2] {
        assert_eq!(&std::fs::read_to_string(root.join(rel)).unwrap(), text);
    }
    assert_eq!(
        std::fs::read_to_string(root.join(files[2].0)).unwrap(),
        "export const app = 1;\n"
    );
}
