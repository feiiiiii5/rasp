#![cfg(windows)]

use std::path::Path;
use std::process::{Command, Output};

const UNFORMATTED: &str = "x=1\n";

fn run(command: &mut Command) -> Output {
    let output = command.output().unwrap_or_else(|error| panic!("{error}"));
    assert!(output.status.success(), "{}", text(&output));
    output
}

fn text(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

fn project(root: &Path) {
    for (path, text) in [
        ("rasp.toml", "[files]\nexclude = [\"generated/**\"]\n"),
        (".raspignore", "legacy/\n"),
        ("generated/a.py", UNFORMATTED),
        ("legacy/a.py", UNFORMATTED),
        ("app/a.py", UNFORMATTED),
    ] {
        let path = root.join(path);
        path.parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(&path, text))
            .unwrap_or_else(|error| panic!("{error}"));
    }
    std::fs::create_dir_all(root.join(".git")).unwrap_or_else(|error| panic!("{error}"));
}

fn only_the_app_is_formatted(real: &Path, entered: &Path) {
    let output = run(Command::new(env!("CARGO_BIN_EXE_rasp"))
        .arg("fmt")
        .current_dir(entered)
        .env("NO_COLOR", "1")
        .env("RASP_NO_CACHE", "1"));
    for (path, wanted) in [
        ("app/a.py", "x = 1\n"),
        ("generated/a.py", UNFORMATTED),
        ("legacy/a.py", UNFORMATTED),
    ] {
        let found = std::fs::read_to_string(real.join(path));
        let found = found.unwrap_or_else(|error| panic!("{error}"));
        assert_eq!(
            found,
            wanted,
            "{path} from {}: {}",
            entered.display(),
            text(&output)
        );
    }
}

#[test]
fn python_excludes_hold_behind_a_junction() {
    let dir = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let (real, link) = (dir.path().join("real"), dir.path().join("link"));
    project(&real);
    drop(run(Command::new("cmd")
        .args(["/d", "/c", "mklink", "/J"])
        .arg(&link)
        .arg(&real)));
    only_the_app_is_formatted(&real, &link);
}

#[test]
fn python_excludes_hold_behind_a_short_name() {
    let dir = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let real = dir.path().join("a folder with a long name");
    project(&real);
    let output = run(Command::new("cmd")
        .args(["/d", "/c", "for %I in (.) do @echo %~sI"])
        .current_dir(&real));
    let short = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    only_the_app_is_formatted(&real, Path::new(&short));
}
