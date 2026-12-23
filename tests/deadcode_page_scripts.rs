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

const PACKAGE: &str = r#"{"private":true}"#;
const COMPOSER: &str = "{}\n";

#[test]
fn the_modules_php_names_are_used() {
    let unused = unused_files(&[
        ("package.json", PACKAGE),
        ("composer.json", COMPOSER),
        (
            "includes/assets.php",
            "<?php\nwp_enqueue_script( 'shop', SHOP_URL . '/js/admin.min.js' );\nwp_enqueue_script( 'cart', SHOP_URL . 'cart.js' );\n",
        ),
        (
            "templates/page.twig",
            "<script type=\"module\" src=\"/js/page.js\"></script>\n",
        ),
        ("assets/js/admin.js", "import './part';\n"),
        ("assets/js/part.js", "export default 1;\n"),
        ("assets/js/cart.js", "import './part';\n"),
        ("assets/js/page.js", "import './part';\n"),
        ("assets/js/old.js", "import './part';\n"),
    ]);
    assert_eq!(unused, ["assets/js/old.js"]);
}

#[test]
fn the_scripts_a_block_file_names_are_used() {
    let unused = unused_files(&[
        ("package.json", PACKAGE),
        ("shop.php", "<?php\n"),
        (
            "blocks/cart/block.json",
            "{\"editorScript\":\"file:./edit.js\"}\n",
        ),
        ("blocks/cart/edit.js", "import './part';\n"),
        ("blocks/cart/part.js", "export default 1;\n"),
        ("blocks/cart/old.js", "export default 2;\n"),
    ]);
    assert_eq!(unused, ["blocks/cart/old.js"]);
}

#[test]
fn a_script_that_is_no_module_is_not_reported_in_a_php_project() {
    let files = [
        ("package.json", PACKAGE),
        ("js/i18n/de.js", "jQuery.shop = { close: 'Zu' };\n"),
        (
            "js/lib.js",
            "(function (factory) {\n  if (typeof module === 'object') module.exports = factory(require('jquery'));\n  else factory(jQuery);\n})(function () {});\n",
        ),
        (
            "js/common.js",
            "const path = require('path');\nmodule.exports = path;\n",
        ),
        ("js/value.js", "exports.value = 1;\n"),
        ("js/module.js", "export const a = 1;\n"),
    ];
    let all = unused_files(&files);
    assert_eq!(
        all,
        [
            "js/common.js",
            "js/i18n/de.js",
            "js/lib.js",
            "js/module.js",
            "js/value.js"
        ]
    );
    let mut php = files.to_vec();
    php.push(("composer.json", COMPOSER));
    assert_eq!(
        unused_files(&php),
        ["js/common.js", "js/module.js", "js/value.js"]
    );
}

#[test]
fn the_web_root_and_the_packages_of_a_php_project_are_not_reported() {
    let unused = unused_files(&[
        ("package.json", PACKAGE),
        ("composer.json", COMPOSER),
        ("public/build/assets/app-1a2b.js", "export default 1;\n"),
        ("vendor/shop/ui/src/app.js", "export default 2;\n"),
        ("src/old.js", "export default 3;\n"),
    ]);
    assert_eq!(unused, ["src/old.js"]);
}
