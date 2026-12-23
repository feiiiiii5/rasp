#![cfg(feature = "js")]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const INPUTS: &[(&str, &str)] = &[
    (
        "css",
        include_str!("fixtures/css-comment-positions/css.txt"),
    ),
    (
        "scss",
        include_str!("fixtures/css-comment-positions/scss.txt"),
    ),
    (
        "less",
        include_str!("fixtures/css-comment-positions/less.txt"),
    ),
];

fn stylesheets(dir: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            stylesheets(&path, found);
        } else if path
            .extension()
            .is_some_and(|extension| ["css", "scss", "less"].iter().any(|css| extension == *css))
        {
            found.push(path);
        }
    }
}

fn project(files: &[(String, String)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".git")).unwrap();
    for (name, text) in files {
        std::fs::write(dir.path().join(name), text).unwrap();
    }
    dir
}

fn format(root: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "--no-cache"])
        .current_dir(root)
        .env("NO_COLOR", "1")
        .output()
        .unwrap()
}

#[test]
fn a_file_without_a_final_newline_formats_the_same() {
    let mut paths = Vec::new();
    stylesheets(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures"),
        &mut paths,
    );
    assert!(paths.len() > 10, "{paths:?}");
    let mut sources: Vec<(String, String)> = paths
        .iter()
        .enumerate()
        .map(|(index, path)| {
            let extension = path.extension().unwrap().to_str().unwrap();
            (
                format!("{index}.{extension}"),
                std::fs::read_to_string(path).unwrap(),
            )
        })
        .collect();
    for (language, inputs) in INPUTS {
        for (line, input) in inputs.lines().enumerate() {
            sources.push((
                format!("line-{line}.{language}"),
                format!("{}\n", input.replace(['|', '¦'], "")),
            ));
        }
    }
    let cut: Vec<(String, String)> = sources
        .iter()
        .map(|(name, text)| (name.clone(), text.trim_end().to_owned()))
        .collect();
    let complete = project(&sources);
    let shortened = project(&cut);
    let expected = format(complete.path());
    let actual = format(shortened.path());
    assert_eq!(actual.status.code(), expected.status.code());
    assert_eq!(
        String::from_utf8_lossy(&actual.stderr),
        String::from_utf8_lossy(&expected.stderr)
    );
    for (name, _) in &sources {
        assert_eq!(
            std::fs::read_to_string(shortened.path().join(name))
                .unwrap()
                .trim_end(),
            std::fs::read_to_string(complete.path().join(name))
                .unwrap()
                .trim_end(),
            "{name}"
        );
    }
}

#[test]
fn a_file_that_ends_after_any_token_is_formatted_or_refused() {
    let mut files = Vec::new();
    for (language, inputs) in INPUTS {
        for (line, input) in inputs.lines().enumerate() {
            let parts: Vec<&str> = input.split(['|', '¦']).collect();
            for end in 1..parts.len() {
                files.push((format!("{line}-{end}.{language}"), parts[..end].concat()));
            }
        }
    }
    let project = project(&files);
    let output = format(project.path());
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(!errors.contains("panicked"), "{errors}");
    let written: Vec<String> = files
        .iter()
        .map(|(name, _)| std::fs::read_to_string(project.path().join(name)).unwrap())
        .collect();
    let again = format(project.path());
    let errors = String::from_utf8_lossy(&again.stderr);
    assert!(!errors.contains("panicked"), "{errors}");
    for ((name, source), written) in files.iter().zip(&written) {
        assert_eq!(
            &std::fs::read_to_string(project.path().join(name)).unwrap(),
            written,
            "a second run changes {source:?}"
        );
    }
}

#[test]
fn a_file_that_ends_inside_a_string_is_refused() {
    let source = "a {\n  b: c;\n}\n@d e\";";
    let project = project(&[("a.css".to_owned(), source.to_owned())]);
    let output = format(project.path());
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert_eq!(
        std::fs::read_to_string(project.path().join("a.css")).unwrap(),
        source
    );
}
