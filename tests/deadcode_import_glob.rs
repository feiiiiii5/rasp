use std::path::Path;
use std::process::Command;

fn unused_files(files: &[(&str, &str)]) -> Vec<String> {
    let dir = tempfile::tempdir().unwrap();
    for (rel, text) in files {
        let path = dir.path().join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    listed(dir.path())
}

fn listed(root: &Path) -> Vec<String> {
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["deadcode", "--reporter", "json"])
        .current_dir(root)
        .output()
        .unwrap();
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let mut files: Vec<String> = report["js"]["issues"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|issue| issue["files"].as_array().unwrap())
        .map(|file| file["name"].as_str().unwrap().to_owned())
        .collect();
    files.sort();
    files
}

#[test]
fn files_loaded_with_import_meta_glob_are_used() {
    let unused = unused_files(&[
        (
            "package.json",
            r#"{"private":true,"main":"src/index.js","devDependencies":{"vite":"^7.0.0"}}"#,
        ),
        (
            "src/index.js",
            "console.log(\n  import.meta.glob('./pages/**/*.js'),\n  import.meta.glob(['../lang/*.js', '!../lang/draft.js'], { eager: true }),\n  import.meta.glob('/root/*.js'),\n);\n",
        ),
        ("src/pages/home.js", "export const home = 1;\n"),
        ("src/pages/user/show.js", "import '../../part';\n"),
        ("src/part.js", "console.log('part');\n"),
        ("lang/en.js", "export default {};\n"),
        ("lang/draft.js", "export default {};\n"),
        ("root/top.js", "export default 1;\n"),
        ("src/old.js", "export default 2;\n"),
    ]);
    assert_eq!(unused, ["lang/draft.js", "src/old.js"]);
}

#[test]
fn files_loaded_with_require_context_are_used() {
    let unused = unused_files(&[
        (
            "package.json",
            r#"{"private":true,"main":"src/index.js","devDependencies":{"webpack":"^5.0.0"}}"#,
        ),
        (
            "src/index.js",
            "require.context('./controllers', true, /_CONTROLLER\\.js$/i);\nrequire.context('./flat/', false);\nrequire.context('@symfony/stimulus-bridge/lazy-controller-loader!./lazy', true, /\\.js$/);\n",
        ),
        (
            "src/controllers/menu/open_controller.js",
            "export default 1;\n",
        ),
        ("src/controllers/helper.js", "export default 2;\n"),
        ("src/lazy/menu_controller.js", "export default 5;\n"),
        ("src/flat/one.js", "export default 3;\n"),
        ("src/flat/deep/two.js", "export default 4;\n"),
    ]);
    assert_eq!(
        unused,
        ["src/controllers/helper.js", "src/flat/deep/two.js"]
    );
}

#[test]
fn files_named_by_a_pattern_in_an_import_are_used() {
    let unused = unused_files(&[
        (
            "package.json",
            r#"{"private":true,"main":"src/index.js","devDependencies":{"esbuild-rails":"^1.0.0"}}"#,
        ),
        (
            "src/index.js",
            "import controllers from './**/*_controller.js';\nconsole.log(controllers);\n",
        ),
        ("src/menu/open_controller.js", "export default 1;\n"),
        ("src/menu/old.js", "export default 2;\n"),
    ]);
    assert_eq!(unused, ["src/menu/old.js"]);
}
