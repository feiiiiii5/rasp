use std::process::Command;

const ENCRYPTED: &str = "kq0 teh recieve L7+p--rK0FHDpNsQ2/OFgQ--B60Pb0eTttvdoxS1Y7zioQ==";

fn after(arguments: &[&str]) -> Vec<(String, String)> {
    let dir = tempfile::tempdir().unwrap();
    let names = [
        "config/credentials.yml.enc",
        ".env.encrypted",
        "key.gpg",
        "key.AGE",
        "a.txt",
    ];
    std::fs::create_dir_all(dir.path().join("config")).unwrap();
    for name in names {
        std::fs::write(dir.path().join(name), ENCRYPTED).unwrap();
    }
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(arguments)
        .current_dir(dir.path())
        .env("RASP_NO_CACHE", "1")
        .env_remove("GITHUB_ACTIONS")
        .output()
        .unwrap();
    assert_ne!(output.status.code(), Some(2));
    names
        .iter()
        .map(|name| {
            let text = std::fs::read_to_string(dir.path().join(name)).unwrap();
            ((*name).to_owned(), text)
        })
        .collect()
}

fn assert_only_the_text_changed(arguments: &[&str]) {
    for (name, text) in after(arguments) {
        assert_eq!(text == ENCRYPTED, name != "a.txt", "{name}: {text}");
    }
}

#[test]
fn check_fix_leaves_encrypted_files_alone() {
    assert_only_the_text_changed(&["check", "--fix"]);
}

#[test]
fn spell_fix_leaves_encrypted_files_alone() {
    assert_only_the_text_changed(&["spell", "--fix"]);
}
