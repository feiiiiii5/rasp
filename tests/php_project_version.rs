use std::path::{Path, PathBuf};
use std::process::Command;

const SOURCE: &str = "<?php\n\n$a = (new Foo())->bar();\n\nfunction load_everything_from_the_store($first_long_argument, $second_long_argument, $third_long_argument, $fourth_long_argument)\n{\n    return $first_long_argument;\n}\n";

fn mago() -> bool {
    let found = std::env::var_os("RASP_PARITY_MAGO").is_some();
    assert!(
        found || std::env::var_os("CI").is_none(),
        "RASP_PARITY_MAGO must point at the official mago in CI"
    );
    found
}

fn project(files: &[(&str, &str)]) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    _ = Command::new("git")
        .args(["init", "-q"])
        .current_dir(&root)
        .status()
        .unwrap();
    for (rel, text) in files {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    (dir, root)
}

fn rasp(root: &Path, args: &[&str]) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(args)
        .current_dir(root)
        .env_remove("RASP_MAGO")
        .env_remove("MAGO_PHP_VERSION")
        .env_remove("GITHUB_ACTIONS")
        .output()
        .unwrap();
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

fn formatted(files: &[(&str, &str)]) -> String {
    let mut files = files.to_vec();
    files.push(("src/a.php", SOURCE));
    let (_dir, root) = project(&files);
    let log = rasp(&root, &["fmt", "src/a.php"]);
    let text = std::fs::read_to_string(root.join("src/a.php")).unwrap();
    assert_ne!(text, SOURCE, "{log}");
    text
}

#[test]
fn fmt_writes_only_syntax_the_php_of_the_project_reads() {
    if !mago() {
        return;
    }
    for (constraint, parentheses, comma) in [
        ("^8.4", false, true),
        ("^8.1", true, true),
        (">=7.4", true, false),
    ] {
        let manifest = format!("{{\"require\": {{\"php\": \"{constraint}\"}}}}");
        let text = formatted(&[("composer.json", &manifest)]);
        assert_eq!(
            text.contains("(new Foo())->bar()"),
            parentheses,
            "{constraint}: {text}"
        );
        assert_eq!(
            text.contains("$fourth_long_argument,\n)"),
            comma,
            "{constraint}: {text}"
        );
    }
}

#[test]
fn fmt_keeps_to_old_syntax_when_the_project_names_no_php() {
    if !mago() {
        return;
    }
    for manifest in ["{}", "{\"require\": {\"php\": \"*\"}}"] {
        let text = formatted(&[("composer.json", manifest)]);
        assert!(text.contains("(new Foo())->bar()"), "{text}");
        assert!(text.contains("$fourth_long_argument\n)"), "{text}");
    }
}

#[test]
fn fmt_follows_the_mago_config_of_the_project() {
    if !mago() {
        return;
    }
    let manifest = ("composer.json", "{\"require\": {\"php\": \"^8.1\"}}");
    let text = formatted(&[manifest, ("mago.toml", "php-version = \"8.4\"\n")]);
    assert!(text.contains("= new Foo()->bar()"), "{text}");
}

#[test]
fn lint_reports_only_what_the_php_of_the_project_has() {
    if !mago() {
        return;
    }
    let source = "<?php\n\ndeclare(strict_types=1);\n\n$found = strpos($text, 'a') !== false;\n";
    for (constraint, reported) in [("^8.1", true), ("^7.4", false)] {
        let manifest = format!("{{\"require\": {{\"php\": \"{constraint}\"}}}}");
        let (_dir, root) = project(&[("composer.json", &manifest), ("src/a.php", source)]);
        let text = rasp(&root, &["lint", "--output-format", "json", "."]);
        assert_eq!(text.contains("mago/str-contains"), reported, "{text}");
    }
}

#[test]
fn fmt_notices_a_new_mago_config() {
    if !mago() {
        return;
    }
    let manifest = ("composer.json", "{\"require\": {\"php\": \"^8.1\"}}");
    let (_dir, root) = project(&[manifest, ("src/a.php", SOURCE)]);
    let path = root.join("src/a.php");
    for _ in 0..2 {
        drop(rasp(&root, &["fmt", "src/a.php"]));
    }
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("(new Foo())->bar()"), "{text}");
    std::fs::write(root.join("mago.yaml"), "php-version: \"8.4\"\n").unwrap();
    let log = rasp(&root, &["fmt", "src/a.php"]);
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("= new Foo()->bar()"), "{log}{text}");
}

#[test]
fn lint_accepts_attributes_that_older_php_reads_as_comments() {
    if !mago() {
        return;
    }
    let source = "<?php\n\nfinal class Items implements \\Countable\n{\n    #[\\ReturnTypeWillChange]\n    public function count()\n    {\n        return 0;\n    }\n}\n";
    let (_dir, root) = project(&[
        (
            "composer.json",
            "{ \"require\": { \"php\": \"^7.1 || ^8.0\" } }\n",
        ),
        ("src/Items.php", source),
    ]);
    let found = rasp(&root, &["lint", "."]);
    assert!(!found.contains("mago/semantics"), "{found}");
}
