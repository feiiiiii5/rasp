use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};

const MESSY: &str = "let a  =  1\nlet b  =  2\nlet c  =  3\n";

fn rasp(dir: &Path, args: &[&str], stdin: Option<&str>) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(args)
        .current_dir(dir)
        .env("NO_COLOR", "1")
        .stdin(if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    if let Some(text) = stdin {
        child
            .stdin
            .take()
            .unwrap()
            .write_all(text.as_bytes())
            .unwrap();
    }
    child.wait_with_output().unwrap()
}

fn messy_repo() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".git")).unwrap();
    std::fs::write(dir.path().join("a.js"), MESSY).unwrap();
    dir
}

fn formatted(args: &[&str]) -> String {
    let dir = messy_repo();
    let mut all = vec!["fmt"];
    all.extend_from_slice(args);
    all.push("a.js");
    let output = rasp(dir.path(), &all, None);
    assert_eq!(output.status.code(), Some(0), "{args:?}: {output:?}");
    std::fs::read_to_string(dir.path().join("a.js")).unwrap()
}

#[test]
fn ranges_format_only_the_selected_lines_or_bytes() {
    assert_eq!(
        formatted(&["--range", "3-3"]),
        "let a  =  1\nlet b  =  2\nlet c = 3;\n"
    );
    assert_eq!(
        formatted(&["--range", "2:1-2:5"]),
        "let a  =  1\nlet b = 2;\nlet c  =  3\n"
    );
    assert_eq!(
        formatted(&["--range-start", "12", "--range-end", "22"]),
        "let a  =  1\nlet b = 2;\nlet c  =  3\n"
    );
    assert_eq!(formatted(&["--range", "9-9"]), MESSY);
}

#[test]
fn a_range_applies_to_stdin() {
    let dir = messy_repo();
    let output = rasp(
        dir.path(),
        &["fmt", "--stdin-filename", "x.js", "--range", "2-2"],
        Some(MESSY),
    );
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "let a  =  1\nlet b = 2;\nlet c  =  3\n"
    );
}

#[test]
fn malformed_ranges_fail_with_exit_two_and_leave_the_file() {
    for (args, message) in [
        (&["--range", "3:3"][..], "--range takes START-END lines"),
        (&["--range", "3"][..], "--range takes START-END lines"),
        (
            &["--range", "3-1"][..],
            "--range end line comes before its start line",
        ),
        (&["--range", "0-2"][..], "invalid line in --range `0-2`"),
        (
            &["--range-start", "x"][..],
            "--range-start takes a byte offset, not `x`",
        ),
    ] {
        let dir = messy_repo();
        let mut all = vec!["fmt"];
        all.extend_from_slice(args);
        all.push("a.js");
        let output = rasp(dir.path(), &all, None);
        assert_eq!(output.status.code(), Some(2), "{args:?}: {output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(message),
            "{args:?}: {output:?}"
        );
        assert_eq!(
            std::fs::read_to_string(dir.path().join("a.js")).unwrap(),
            MESSY,
            "{args:?}"
        );
    }
}
