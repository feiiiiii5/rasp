use std::path::Path;
use std::process::{Command, Output};

fn project(files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".git")).unwrap();
    for (name, text) in files {
        let path = dir.path().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    dir
}

fn rasp(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(args)
        .current_dir(root)
        .env("RASP_NO_CACHE", "1")
        .output()
        .unwrap()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).replace('\\', "/")
}

const TEMPLATE: &[(&str, &str)] = &[
    ("pyproject.toml", "[tool.ruff]\nline-length = 100\n"),
    (
        "template/pyproject.toml",
        "[project]\nname = {{ name }}\n\n[tool.ruff]\n",
    ),
    ("template/a.py", "import os\nx  = 1\n"),
    (
        "unknown/ruff.toml",
        "line-length = 80\nno-such-setting = 1\n",
    ),
    ("unknown/a.py", "import os\nx  = 1\n"),
    ("package/b.py", "import os\nx  = 1\n"),
    ("data.json", "{\"a\":1}\n"),
];

#[test]
fn fmt_formats_everything_beside_a_folder_with_an_unreadable_config() {
    let dir = project(TEMPLATE);
    let out = rasp(dir.path(), &["fmt"]);
    let errors = text(&out.stderr);
    assert_eq!(out.status.code(), Some(2), "{errors}");
    for (folder, config) in [
        ("template", "template/pyproject.toml"),
        ("unknown", "unknown/ruff.toml"),
    ] {
        assert!(
            errors.contains(&format!(
                "error: the Python files under {folder} were not formatted, because ruff cannot read {config}: "
            )),
            "{errors}"
        );
    }
    let read = |name: &str| std::fs::read_to_string(dir.path().join(name)).unwrap();
    assert_eq!(read("package/b.py"), "import os\n\nx = 1\n");
    assert_eq!(read("data.json"), "{ \"a\": 1 }\n");
    assert_eq!(read("template/a.py"), "import os\nx  = 1\n");
    assert_eq!(read("unknown/a.py"), "import os\nx  = 1\n");
}

#[test]
fn lint_reports_everything_beside_a_folder_with_an_unreadable_config() {
    let dir = project(TEMPLATE);
    let out = rasp(dir.path(), &["lint", "--output-format", "json"]);
    assert_eq!(out.status.code(), Some(2), "{}", text(&out.stderr));
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let paths: std::collections::BTreeSet<&str> = report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|found| found["path"].as_str().unwrap())
        .collect();
    assert_eq!(paths, ["package/b.py"].into());
    assert_eq!(report["failed"].as_array().unwrap().len(), 2, "{report}");
    assert_eq!(report["summary"]["complete"], false);
}

#[test]
fn an_unreadable_config_does_not_matter_when_ruff_would_not_read_it() {
    let dir = project(TEMPLATE);
    for args in [
        &["fmt", "--check", "package"][..],
        &["fmt", "--isolated", "--check", "package", "template"],
    ] {
        let out = rasp(dir.path(), args);
        assert!(
            !text(&out.stderr).contains("cannot read"),
            "{}",
            text(&out.stderr)
        );
    }
    let bare = project(&[
        ("template/pyproject.toml", "name = {{ name }}\n"),
        ("b.py", "x = 1\n"),
    ]);
    let out = rasp(bare.path(), &["lint"]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
}

#[test]
fn naming_a_path_below_an_unreadable_config_gives_up_only_on_its_python_files() {
    let dir = project(&[
        ("template/pyproject.toml", "name = {{ name }}\n"),
        ("template/a.py", "import os\nx  = 1\n"),
        ("template/notes/a.md", "* one\n"),
        ("template/notes/data.json", "{\"a\":1}\n"),
        ("package/b.py", "import os\nx  = 1\n"),
        ("broken/pyproject.toml", "name = {{ name }}\n"),
        ("broken/c.py", "x  = 1\n"),
    ]);
    let read = |name: &str| std::fs::read_to_string(dir.path().join(name)).unwrap();
    let out = rasp(dir.path(), &["fmt", "template/notes"]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    assert_eq!(read("template/notes/data.json"), "{ \"a\": 1 }\n");
    assert_eq!(read("template/notes/a.md"), "- one\n");

    let out = rasp(dir.path(), &["fmt", "template/a.py", "package/b.py"]);
    let errors = text(&out.stderr);
    assert_eq!(out.status.code(), Some(2), "{errors}");
    assert_eq!(errors.matches("cannot read").count(), 1, "{errors}");
    assert!(
        errors.contains("under template were not formatted"),
        "{errors}"
    );
    assert_eq!(read("template/a.py"), "import os\nx  = 1\n");
    assert_eq!(read("package/b.py"), "import os\n\nx = 1\n");

    for args in [&["lint", "template/a.py"][..], &["lint", "template"]] {
        let out = rasp(dir.path(), args);
        let errors = text(&out.stderr);
        assert_eq!(out.status.code(), Some(2), "{errors}");
        assert!(
            errors.contains("under template were not linted"),
            "{errors}"
        );
    }
}

#[test]
fn staged_files_do_not_depend_on_an_unreadable_config_elsewhere() {
    let dir = project(TEMPLATE);
    let git = |args: &[&str]| {
        let status = Command::new("git")
            .args(args)
            .current_dir(dir.path())
            .status();
        assert!(status.unwrap().success());
    };
    std::fs::remove_dir(dir.path().join(".git")).unwrap();
    git(&["init", "-q"]);
    git(&["add", "package/b.py"]);
    let out = rasp(dir.path(), &["fmt", "--staged"]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    git(&["add", "template/a.py"]);
    let out = rasp(dir.path(), &["fmt", "--staged"]);
    let errors = text(&out.stderr);
    assert_eq!(out.status.code(), Some(2), "{errors}");
    assert!(
        errors.contains("under template were not formatted"),
        "{errors}"
    );
    assert!(!errors.contains("under unknown"), "{errors}");
}
