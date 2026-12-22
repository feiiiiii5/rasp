use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const REL: &str = "src/main/kotlin/Close.kt";

const SOURCE: &str = "package demo

fun close() {
    try {
        first()
    }
    // the first one is closed
    catch (_: IllegalStateException) { second( ) }
    /* the last one */
    finally {
        third()
    }
    try {
        first()
    } catch (_: IllegalStateException) {
        second()
    } // always
    finally { third() }
    if (last()) {
        first()
    }
    // otherwise
    else { second() }
}
";

const FORMATTED: &str = "package demo

fun close() {
    try {
        first()
    }
    // the first one is closed
    catch (_: IllegalStateException) {
        second()
    }
    // the last one
    finally {
        third()
    }
    try {
        first()
    } catch (_: IllegalStateException) {
        second()
    } // always
    finally {
        third()
    }
    if (last()) {
        first()
    }
    // otherwise
    else {
        second()
    }
}
";

const PLAIN: &str = "package demo

fun open() {
    try {
        first()
    }
    catch (_: IllegalStateException) {
        second()
    }
}
";

const PLAIN_FORMATTED: &str = "package demo

fun open() {
    try {
        first()
    } catch (_: IllegalStateException) {
        second()
    }
}
";

fn java() -> Option<PathBuf> {
    let java = std::env::var_os("RASP_PARITY_JAVA").map(PathBuf::from);
    assert!(
        java.is_some() || std::env::var_os("CI").is_none(),
        "RASP_PARITY_JAVA must point at Java in CI"
    );
    java
}

fn rasp(root: &Path, java: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_rasp"));
    _ = command
        .args(args)
        .current_dir(root)
        .env("RASP_JAVA", java)
        .env("RASP_NO_CACHE", "1")
        .env_remove("RASP_KTLINT")
        .env_remove("GITHUB_ACTIONS");
    command
}

fn project() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("src/main/kotlin");
    std::fs::create_dir_all(dir.path().join(".git")).unwrap();
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(dir.path().join(REL), SOURCE).unwrap();
    std::fs::write(folder.join("Open.kt"), PLAIN).unwrap();
    dir
}

#[test]
fn a_comment_before_catch_or_finally_keeps_its_line() {
    let Some(java) = java() else {
        return;
    };
    for args in [&["fmt", "."][..], &["lint", "--fix", "."][..]] {
        let dir = project();
        for run in 1..=2 {
            let output = rasp(dir.path(), &java, args).output().unwrap();
            let read = |rel: &str| std::fs::read_to_string(dir.path().join(rel)).unwrap();
            let shown = String::from_utf8_lossy(&output.stderr);
            assert_eq!(read(REL), FORMATTED, "run {run} of {args:?}: {shown}");
            assert_eq!(read("src/main/kotlin/Open.kt"), PLAIN_FORMATTED);
        }
    }
}

#[test]
fn stdin_keeps_the_line_of_a_comment_before_catch_or_finally() {
    let Some(java) = java() else {
        return;
    };
    let dir = project();
    let mut child = rasp(dir.path(), &java, &["fmt", "--stdin-filepath", REL])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(SOURCE.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert_eq!(String::from_utf8(output.stdout).unwrap(), FORMATTED);
}
