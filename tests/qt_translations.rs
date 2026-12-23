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
        ("i18n/app_nl.ts", MESSAGES.to_owned()),
        (
            "i18n/app_sv.ts",
            MESSAGES.replace(
                "version=\"2.1\" language=\"de\"",
                "language=\"sv\" version=\"2.1\"",
            ),
        ),
        (
            "i18n/app_en.ts",
            MESSAGES.replace("version=\"2.1\" language=\"de\"", "sourcelanguage=\"en\""),
        ),
        (
            "i18n/app.ts",
            "<TS extends object = object>(app: TS) => app\n".to_owned(),
        ),
    ];
    for (rel, text) in &files {
        std::fs::write(root.join(rel), text).unwrap();
    }
    let lint = rasp(root, &["lint", "--output-format", "json"]);
    let report: serde_json::Value = serde_json::from_slice(&lint.stdout).unwrap();
    let found: Vec<_> = report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|finding| (&finding["path"], &finding["rule"]))
        .collect();
    let unused = serde_json::json!("oxlint/eslint/no-unused-expressions");
    assert_eq!(found, [(&serde_json::json!("i18n/app.ts"), &unused)]);
    let fmt = rasp(root, &["fmt"]);
    assert!(
        fmt.status.success(),
        "{}{}",
        String::from_utf8_lossy(&fmt.stdout),
        String::from_utf8_lossy(&fmt.stderr)
    );
    for (rel, text) in &files[..5] {
        assert_eq!(&std::fs::read_to_string(root.join(rel)).unwrap(), text);
    }
    assert_eq!(
        std::fs::read_to_string(root.join(files[5].0)).unwrap(),
        "<TS extends object = object>(app: TS) => app;\n"
    );
}
