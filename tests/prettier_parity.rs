use std::path::{Path, PathBuf};
use std::process::Command;

fn prettier() -> PathBuf {
    if let Some(path) = std::env::var_os("RASP_PARITY_PRETTIER") {
        return PathBuf::from(path);
    }
    let names: &[&str] = if cfg!(windows) {
        &["prettier.cmd", "prettier.exe"]
    } else {
        &["prettier"]
    };
    std::env::var_os("PATH")
        .map_or_default(|paths| {
            std::env::split_paths(&paths)
                .flat_map(|dir| names.iter().map(move |name| dir.join(name)))
                .collect::<Vec<_>>()
        })
        .into_iter()
        .find(|path| path.is_file())
        .unwrap_or_else(|| panic!("prettier must be installed to run the parity tests"))
}

fn project() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    std::fs::create_dir_all(root.join(".git")).unwrap();
    for (rel, text) in [
        ("bad.js", "let = ;\n".to_owned()),
        ("messy.js", "a  =  1\n".to_owned()),
        ("ok.js", "a = 1;\n".to_owned()),
        (
            "deep.json",
            format!("{}{}\n", "[".repeat(5000), "]".repeat(5000)),
        ),
    ] {
        std::fs::write(root.join(rel), text).unwrap();
    }
    (dir, root)
}

fn exit_code(program: &Path, prefix: &[&str], args: &[&str]) -> Option<i32> {
    let (_dir, root) = project();
    Command::new(program)
        .args(prefix)
        .args(args)
        .current_dir(&root)
        .output()
        .unwrap()
        .status
        .code()
}

#[test]
fn fmt_exit_codes_match_prettier_for_failures_and_unformatted_files() {
    let prettier = prettier();
    let rasp = PathBuf::from(env!("CARGO_BIN_EXE_rasp"));
    let runs: &[&[&str]] = &[
        &["--check", "ok.js"],
        &["--check", "messy.js"],
        &["--check", "bad.js"],
        &["--check", "bad.js", "messy.js"],
        &["--check", "deep.json", "messy.js"],
        &["--list-different", "messy.js"],
        &["--list-different", "bad.js", "messy.js"],
        &["--list-different", "deep.json"],
        &["--write", "messy.js"],
        &["--write", "bad.js", "messy.js"],
        &["--write", "deep.json"],
    ];
    for args in runs {
        let expected = exit_code(&prettier, &[], args);
        let rasp_args: Vec<&str> = args
            .iter()
            .copied()
            .filter(|arg| *arg != "--write")
            .collect();
        assert_eq!(
            exit_code(&rasp, &["fmt"], &rasp_args),
            expected,
            "rasp fmt {args:?}"
        );
    }
}

fn config_project(config: &str, text: &str) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    std::fs::create_dir_all(root.join(".git")).unwrap();
    for (rel, body) in [
        (config, text),
        ("messy.js", "a  =  1\n"),
        ("ok.js", "a = 1;\n"),
    ] {
        std::fs::write(root.join(rel), body).unwrap();
    }
    (dir, root)
}

fn config_exit_code(
    config: (&str, &str),
    program: &Path,
    prefix: &[&str],
    args: &[&str],
) -> Option<i32> {
    let (_dir, root) = config_project(config.0, config.1);
    Command::new(program)
        .args(prefix)
        .args(args)
        .current_dir(&root)
        .output()
        .unwrap()
        .status
        .code()
}

#[test]
fn fmt_exit_codes_match_prettier_when_the_config_cannot_be_loaded() {
    let prettier = prettier();
    let rasp = PathBuf::from(env!("CARGO_BIN_EXE_rasp"));
    let configs = [
        (".prettierrc.cjs", "throw new Error(\"boom\");\n"),
        (".prettierrc.cjs", "module.exports = { semi: false,, };\n"),
        (".prettierrc", "{\"semi\": false,,}\n"),
    ];
    let runs: &[&[&str]] = &[
        &["--check", "ok.js"],
        &["--check", "messy.js"],
        &["--check", "ok.js", "messy.js"],
        &["--list-different", "ok.js"],
        &["--write", "messy.js"],
    ];
    for config in configs {
        for args in runs {
            let expected = config_exit_code(config, &prettier, &[], args);
            assert_eq!(expected, Some(2), "prettier {args:?} with {config:?}");
            let rasp_args: Vec<&str> = args
                .iter()
                .copied()
                .filter(|arg| *arg != "--write")
                .collect();
            assert_eq!(
                config_exit_code(config, &rasp, &["fmt"], &rasp_args),
                expected,
                "rasp fmt {args:?} with {config:?}"
            );
        }
    }
}
