use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn project(files: &[(&str, &str)]) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    std::fs::create_dir_all(root.join(".git")).unwrap();
    for (rel, text) in files {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    (dir, root)
}

fn rasp(root: &Path, args: &[&str], path: Option<&Path>) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_rasp"));
    _ = command
        .args(args)
        .current_dir(root)
        .env_remove("GITHUB_ACTIONS")
        .env("NO_COLOR", "1");
    if let Some(path) = path {
        _ = command.env("PATH", path);
    }
    command.output().unwrap()
}

fn printed(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

fn node_available() -> bool {
    let found = Command::new("node")
        .arg("--version")
        .output()
        .is_ok_and(|output| output.status.success());
    assert!(
        found || std::env::var_os("CI").is_none(),
        "node must be on PATH in CI"
    );
    found
}

const COMPUTED: &str = "module.exports = (() => ({ semi: false, singleQuote: true }))()\n";

#[test]
fn node_evaluates_a_config_that_cannot_be_read_statically() {
    if !node_available() {
        return;
    }
    let (_dir, root) = project(&[
        (".prettierrc.js", COMPUTED),
        ("src/clean.js", "let a = 'x'\n"),
        ("src/messy.js", "let b = \"y\";\n"),
    ]);
    let output = rasp(&root, &["fmt", "--check", "src"], None);
    let text = printed(&output);
    assert!(text.contains("would reformat src/messy.js"), "{text}");
    assert!(!text.contains("src/clean.js"), "{text}");
    assert!(!text.contains("failed"), "{text}");
    assert_eq!(output.status.code(), Some(1), "{text}");
    let fixed = rasp(&root, &["fmt", "src"], None);
    assert!(fixed.status.success(), "{}", printed(&fixed));
    assert_eq!(
        std::fs::read_to_string(root.join("src/messy.js")).unwrap(),
        "let b = 'y'\n",
        "the options node resolved were applied"
    );
}

#[test]
fn without_node_a_dynamic_config_is_reported_once() {
    let (_dir, root) = project(&[
        (".prettierrc.js", COMPUTED),
        ("a.js", "let a = 1\n"),
        ("b.js", "let b = 2\n"),
        ("c.js", "let c = 3\n"),
        ("pkg/.prettierrc.cjs", COMPUTED),
        ("pkg/d.js", "let d = 4\n"),
        ("pkg/e.js", "let e = 5\n"),
    ]);
    let empty = tempfile::tempdir().unwrap();
    let output = rasp(&root, &["fmt", "--check", "."], Some(empty.path()));
    let text = printed(&output);
    let failed: Vec<&str> = text.lines().filter(|l| l.starts_with("failed")).collect();
    assert_eq!(failed.len(), 2, "{text}");
    assert!(
        failed
            .iter()
            .any(|l| l.starts_with("failed .prettierrc.js ")),
        "{text}"
    );
    assert!(
        failed
            .iter()
            .any(|l| l.starts_with("failed pkg/.prettierrc.cjs ")),
        "{text}"
    );
    assert!(
        failed.iter().all(|l| l.contains("node is not on PATH")),
        "{text}"
    );
    assert_eq!(output.status.code(), Some(2), "{text}");
}

#[test]
fn a_config_that_destructures_its_parent_needs_no_node() {
    let (_dir, root) = project(&[
        (
            ".prettierrc.js",
            "const config = {\n    semi: false,\n    plugins: [\"prettier-plugin-packagejson\"],\n}\nmodule.exports = config\n",
        ),
        (
            "packages/codemod/.prettierrc.js",
            "const { plugins, ...config } = require(\"../../.prettierrc.js\")\nmodule.exports = config\n",
        ),
        ("packages/codemod/src/a.ts", "export const a = 1;\n"),
    ]);
    let empty = tempfile::tempdir().unwrap();
    let output = rasp(
        &root,
        &["fmt", "--check", "packages/codemod/src"],
        Some(empty.path()),
    );
    let text = printed(&output);
    assert!(!text.contains("failed"), "{text}");
    assert!(
        text.contains("would reformat packages/codemod/src/a.ts"),
        "semi: false from the parent config applies: {text}"
    );
}
