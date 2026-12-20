use std::path::Path;
use std::process::{Command, Output};

use serde_json::Value;

fn doctor(root: &Path, home: &Path, args: &[&str], offline: bool) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_rasp"));
    _ = command
        .arg("doctor")
        .args(args)
        .current_dir(root)
        .env("NO_COLOR", "1")
        .env("RASP_HOME", home)
        .env_remove("RASP_DOCTOR_INDEX_URL")
        .env_remove("RASP_DOCTOR_TEST_KEY")
        .env_remove("CI")
        .env_remove("GITHUB_ACTIONS");
    if offline {
        _ = command.env("RASP_OFFLINE", "1");
    } else {
        _ = command.env_remove("RASP_OFFLINE");
    }
    command.output().unwrap()
}

fn text(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

fn strict(output: &Output) -> (String, String) {
    let report: Value = serde_json::from_slice(&output.stdout)
        .unwrap_or_else(|error| panic!("{error}: {}", text(output)));
    let pack = report["packs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|pack| pack["name"] == "rasp/strict")
        .unwrap()
        .clone();
    (
        pack["version"].as_str().unwrap().to_owned(),
        pack["source"].as_str().unwrap().to_owned(),
    )
}

#[test]
#[ignore = "reads the live pack index at rasp.pulkit.page"]
fn the_live_index_locks_verifies_and_survives_going_offline() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("shop");
    let home = dir.path().join("home");
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("package.json"), r#"{ "name": "shop" }"#).unwrap();
    std::fs::write(
        root.join("rasp.toml"),
        "[doctor]\npacks = [\"rasp/strict@^1\"]\n",
    )
    .unwrap();
    std::fs::write(
        root.join("src/cart.js"),
        "export const total = (items) => items.length;\n",
    )
    .unwrap();
    let update = doctor(&root, &home, &["update"], false);
    if text(&update).contains("needs a newer rasp than") {
        assert_eq!(update.status.code(), Some(2), "{}", text(&update));
        return;
    }
    assert_eq!(update.status.code(), Some(0), "{}", text(&update));
    let lock: toml::Table =
        toml::from_str(&std::fs::read_to_string(root.join(".rasp/doctor.lock")).unwrap()).unwrap();
    let entry = lock["pack"][0].as_table().unwrap();
    let version = entry["version"].as_str().unwrap().to_owned();
    let sha = entry["sha256"].as_str().unwrap().to_owned();
    assert_eq!(entry["signer"].as_str(), Some("rasp-2026"));
    assert_eq!(
        entry["url"].as_str().unwrap(),
        format!("https://rasp.pulkit.page/doctor/v1/packs/rasp/strict/{version}.json")
    );
    let pinned: Value =
        serde_json::from_str(include_str!("fixtures/doctor/published.json")).unwrap();
    let built_in = pinned
        .get(format!("rasp/strict@{version}"))
        .is_some_and(|pack| pack["sha256"] == sha.as_str());
    assert_eq!(
        home.join("packs/sha256")
            .join(format!("{sha}.json"))
            .is_file(),
        !built_in,
        "only a pack that is not built in is downloaded"
    );

    let args = ["--locked", "--format", "json"];
    assert_eq!(
        strict(&doctor(&root, &home, &args, true)),
        (version.clone(), "locked".to_owned())
    );
    std::fs::remove_dir_all(home.join("packs")).unwrap();
    let offline = doctor(&root, &home, &args, true);
    if built_in {
        assert_eq!(strict(&offline), (version, "locked".to_owned()));
    } else {
        assert_eq!(offline.status.code(), Some(2), "{}", text(&offline));
        assert!(
            text(&offline).contains("while online"),
            "{}",
            text(&offline)
        );
    }
}
