use std::path::Path;
use std::process::Command;

fn write(root: &Path, files: &[(&str, &str)]) {
    for (rel, text) in files {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
}

fn unused_files(files: &[(&str, &str)]) -> Vec<String> {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), files);
    listed(dir.path(), "files")
}

fn listed(root: &Path, kind: &str) -> Vec<String> {
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["deadcode", "--reporter", "json"])
        .current_dir(root)
        .output()
        .unwrap();
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let mut names: Vec<String> = report["js"]["issues"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|issue| issue[kind].as_array().unwrap())
        .map(|found| found["name"].as_str().unwrap().to_owned())
        .collect();
    names.sort();
    names
}

const APPLICATION: &str = "module Shop\n  class Application < Rails::Application\n  end\nend\n";

#[test]
fn the_bundled_scripts_of_a_rails_app_are_used() {
    let unused = unused_files(&[
        (
            "package.json",
            r#"{"private":true,"dependencies":{"@hotwired/stimulus":"^3.2.0"}}"#,
        ),
        ("config/application.rb", APPLICATION),
        ("app/javascript/application.js", "import './used';\n"),
        ("app/javascript/used.js", "console.log(1);\n"),
        ("app/javascript/shared/unused.js", "console.log(2);\n"),
        ("app/javascript/packs/admin/users.js", "console.log(3);\n"),
        ("app/javascript/entrypoints/embed.ts", "console.log(4);\n"),
        (
            "app/javascript/controllers/menu_controller.js",
            "import { Controller } from '@hotwired/stimulus';\nexport default class extends Controller {}\n",
        ),
        ("app/assets/javascripts/legacy.js", "console.log(5);\n"),
        ("app/views/pwa/service-worker.js", "console.log(6);\n"),
        ("spec/javascripts/menu_spec.js", "console.log(7);\n"),
        ("config/webpack/webpack.config.js", "module.exports = {};\n"),
        ("app/assets/config/manifest.js", "//= link_tree ../images\n"),
    ]);
    assert_eq!(unused, ["app/javascript/shared/unused.js"]);
}

#[test]
fn every_script_of_a_rails_app_with_an_import_map_is_used() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        &[
            ("package.json", r#"{"private":true}"#),
            ("config/application.rb", APPLICATION),
            (
                "config/importmap.rb",
                "pin \"application\"\npin \"@hotwired/stimulus\", to: \"stimulus.min.js\"\npin_all_from \"app/javascript/channels\", under: \"channels\"\n",
            ),
            (
                "app/javascript/application.js",
                "import '@hotwired/stimulus';\nimport 'channels/chat';\nimport 'left-pad';\n",
            ),
            ("app/javascript/channels/chat.js", "console.log(1);\n"),
            ("vendor/javascript/chart.js", "console.log(2);\n"),
            ("script/old.js", "console.log(3);\n"),
        ],
    );
    assert_eq!(listed(dir.path(), "files"), ["script/old.js"]);
    assert_eq!(listed(dir.path(), "unlisted"), ["left-pad"]);
}

#[test]
fn the_same_folders_outside_a_rails_app_are_checked() {
    let unused = unused_files(&[
        ("package.json", r#"{"private":true}"#),
        ("app/javascript/application.js", "console.log(1);\n"),
    ]);
    assert_eq!(unused, ["app/javascript/application.js"]);
}
