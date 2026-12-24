#![cfg(feature = "js")]

use std::process::Command;

fn write(root: &std::path::Path, files: &[(&str, &str)]) {
    for (rel, text) in files {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
}

fn deadcode(root: &std::path::Path, args: &[&str]) -> (String, String, Option<i32>) {
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .arg("deadcode")
        .args(args)
        .current_dir(root)
        .env("NO_COLOR", "1")
        .output()
        .unwrap();
    (
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
        output.status.code(),
    )
}

fn native_project(tool: &str, preset: &str, preset_package: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let manifest = format!(
        "{{\"name\":\"phone\",\"main\":\"index.js\",\"dependencies\":{{\"{tool}\":\"1.0.0\",\"react-native\":\"1.0.0\"}},\"devDependencies\":{{\"left-pad\":\"1.0.0\",\"{preset_package}\":\"1.0.0\"}}}}\n"
    );
    let babel = format!("module.exports = {{ presets: ['{preset}'] }};\n");
    write(
        dir.path(),
        &[
            ("package.json", &manifest),
            (
                "node_modules/left-pad/package.json",
                "{\"name\":\"left-pad\"}\n",
            ),
            ("babel.config.js", &babel),
            (
                "index.js",
                "import { AppRegistry } from 'react-native';\nimport { box } from './lib/box';\nimport { row } from './lib/row';\nAppRegistry.registerComponent('phone', () => [box, row]);\n",
            ),
            (
                "lib/box.ios.js",
                "import { near } from './near';\nexport const box = near;\n",
            ),
            ("lib/box.android.js", "export const box = 2;\n"),
            ("lib/near.js", "export const near = 1;\n"),
            ("lib/row.js", "export const row = 1;\n"),
            (
                "lib/row.native.js",
                "import { deep } from './deep';\nexport const row = deep;\n",
            ),
            ("lib/deep.js", "export const deep = 1;\n"),
            ("lib/lost.js", "export const lost = 1;\n"),
        ],
    );
    dir
}

#[test]
fn fix_keeps_platform_files_and_the_babel_preset_of_a_native_app() {
    for (tool, preset, package) in [
        (
            "react",
            "module:@react-native/babel-preset",
            "@react-native/babel-preset",
        ),
        (
            "react",
            "module:metro-react-native-babel-preset",
            "metro-react-native-babel-preset",
        ),
        ("expo", "babel-preset-expo", "babel-preset-expo"),
    ] {
        let dir = native_project(tool, preset, package);
        let (out, err, _) = deadcode(dir.path(), &["--reporter", "json"]);
        assert!(!out.contains("./lib/box"), "{out}{err}");
        for _ in 0..2 {
            drop(deadcode(dir.path(), &["--fix", "--allow-remove-files"]));
        }
        for kept in [
            "babel.config.js",
            "lib/box.ios.js",
            "lib/box.android.js",
            "lib/near.js",
            "lib/row.native.js",
            "lib/deep.js",
        ] {
            assert!(dir.path().join(kept).is_file(), "{package}: {kept}");
        }
        assert!(!dir.path().join("lib/lost.js").exists(), "{package}");
        let box_file = std::fs::read_to_string(dir.path().join("lib/box.android.js")).unwrap();
        assert!(box_file.contains("export const box"), "{box_file}");
        let manifest = std::fs::read_to_string(dir.path().join("package.json")).unwrap();
        assert!(manifest.contains(package), "{manifest}");
        assert!(!manifest.contains("left-pad"), "{manifest}");
    }
}
