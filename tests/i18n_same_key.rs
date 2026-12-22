use std::path::Path;
use std::process::Command;

fn write(root: &Path, path: &str, text: &str) {
    let path = root.join(path);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn translate(root: &Path, args: &[&str]) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["i18n", "translate"])
        .args(args)
        .current_dir(root)
        .env("NO_COLOR", "1")
        .env_remove("GITHUB_ACTIONS")
        .output()
        .unwrap();
    String::from_utf8([output.stdout, output.stderr].concat()).unwrap()
}

const APPS: [(&str, &str); 3] = [
    ("admin", "Dashboard"),
    ("shop", "Buy now"),
    ("blog", "Posts"),
];

fn two_apps() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (app, title) in APPS {
        write(
            dir.path(),
            &format!("apps/{app}/locales/en/common.json"),
            &format!("{{\"save\": \"Save\", \"title\": \"{title}\"}}\n"),
        );
        write(
            dir.path(),
            &format!("apps/{app}/locales/de/common.json"),
            "{}\n",
        );
    }
    dir
}

#[test]
fn a_key_with_another_text_in_each_app_gets_its_own_translation() {
    let dir = two_apps();
    let prompt = translate(dir.path(), &["--print-prompt"]);
    for (app, title) in APPS {
        assert!(
            prompt.contains(&format!(
                "\"apps/{app}/locales/de/common.json:title\": {{\n      \"source\": \"{title}\""
            )),
            "{prompt}"
        );
    }
    assert_eq!(prompt.matches("\"common:save\"").count(), 1, "{prompt}");
    write(
        dir.path(),
        "reply.json",
        "{\"de\": {\"common:save\": \"Sichern\", \"common:title\": \"Falsch\", \"apps/admin/locales/de/common.json:title\": \"\u{dc}bersicht\", \"apps/shop/locales/de/common.json:title\": \"Jetzt kaufen\"}}",
    );
    let output = translate(dir.path(), &["--apply", "reply.json"]);
    let written = |app: &str| {
        std::fs::read_to_string(
            dir.path()
                .join(format!("apps/{app}/locales/de/common.json")),
        )
        .unwrap()
    };
    assert_eq!(
        written("admin"),
        "{\n  \"save\": \"Sichern\",\n  \"title\": \"\u{dc}bersicht\"\n}\n",
        "{output}"
    );
    assert_eq!(
        written("shop"),
        "{\n  \"save\": \"Sichern\",\n  \"title\": \"Jetzt kaufen\"\n}\n",
        "{output}"
    );
    assert_eq!(
        written("blog"),
        "{\n  \"save\": \"Sichern\"\n}\n",
        "{output}"
    );
}

#[test]
fn a_key_filter_still_finds_a_key_that_several_apps_share() {
    let dir = two_apps();
    let prompt = translate(dir.path(), &["--print-prompt", "--key", "common:title"]);
    assert_eq!(prompt.matches(":title\"").count(), APPS.len(), "{prompt}");
    assert!(!prompt.contains(":save\""), "{prompt}");
}
