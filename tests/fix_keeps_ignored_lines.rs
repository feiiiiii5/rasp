use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

fn fix(command: &str, files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (name, text) in files {
        std::fs::write(dir.path().join(name), text).unwrap();
    }
    let out = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args([command, "--fix"])
        .current_dir(dir.path())
        .env("NO_COLOR", "1")
        .env("RASP_NO_CACHE", "1")
        .env_remove("GITHUB_ACTIONS")
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(text.contains("fixed 1 problem in 1 file"), "{text}");
    dir
}

fn read(dir: &Path, name: &str) -> String {
    std::fs::read_to_string(dir.join(name)).unwrap()
}

#[test]
fn check_fix_keeps_lines_with_an_ignore_comment() {
    let dir = fix(
        "check",
        &[(
            "a.txt",
            "a   rasp-ignore trailing-whitespace  \nrasp-ignore-next-line\nb  \nc  \n",
        )],
    );
    assert_eq!(
        read(dir.path(), "a.txt"),
        "a   rasp-ignore trailing-whitespace  \nrasp-ignore-next-line\nb  \nc\n"
    );
}

#[test]
fn check_fix_keeps_a_custom_match_with_an_ignore_comment() {
    let dir = fix(
        "check",
        &[
            (
                "rasp.toml",
                "[[custom]]\nid = \"old\"\npattern = \"old\"\nmessage = \"old\"\nreplace = \"new\"\n",
            ),
            ("a.txt", "old # rasp-ignore custom/old\nold\n"),
        ],
    );
    assert_eq!(
        read(dir.path(), "a.txt"),
        "old # rasp-ignore custom/old\nnew\n"
    );
}

#[test]
fn spell_fix_keeps_lines_with_an_ignore_comment() {
    let dir = fix(
        "spell",
        &[("a.txt", "t\u{65}h cat # rasp-ignore typos\nt\u{65}h dog\n")],
    );
    assert_eq!(
        read(dir.path(), "a.txt"),
        "t\u{65}h cat # rasp-ignore typos\nthe dog\n"
    );
}

#[test]
fn check_fix_keeps_ignored_lines_in_a_file_with_a_bom_and_windows_line_ends() {
    let dir = fix(
        "check",
        &[(
            "a b.txt",
            "\u{feff}\u{e4}  # rasp-ignore\r\n# rasp-ignore-next-line trailing-whitespace, final-newline\r\n\u{1f600}\t\r\nc  \r\nlast  # rasp-ignore final-newline",
        )],
    );
    assert_eq!(
        read(dir.path(), "a b.txt"),
        "\u{feff}\u{e4}  # rasp-ignore\r\n# rasp-ignore-next-line trailing-whitespace, final-newline\r\n\u{1f600}\t\r\nc\r\nlast  # rasp-ignore final-newline"
    );
}

#[test]
fn a_fix_keeps_the_rule_names_in_an_ignore_comment() {
    let config =
        "[[custom]]\nid = \"no-old\"\npattern = \"old\"\nmessage = \"old\"\nreplace = \"new\"\n";
    let text = "# rasp-ignore-next-line custom/no-old, custom/t\u{65}h -- old t\u{65}h\nold\n";
    let dir = fix("check", &[("rasp.toml", config), ("a.txt", text)]);
    let checked = "# rasp-ignore-next-line custom/no-old, custom/t\u{65}h -- new t\u{65}h\nold\n";
    assert_eq!(read(dir.path(), "a.txt"), checked);
    let again = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["check", "--fix", "--format", "compact"])
        .current_dir(dir.path())
        .env("RASP_NO_CACHE", "1")
        .output()
        .unwrap();
    let left = String::from_utf8_lossy(&again.stdout).into_owned();
    assert!(left.contains("a.txt:1:"), "{left}");
    assert!(!left.contains("fixable"), "{left}");
    assert_eq!(read(dir.path(), "a.txt"), checked);
    let dir = fix("spell", &[("a.txt", text)]);
    let spelled = "# rasp-ignore-next-line custom/no-old, custom/t\u{65}h -- old the\nold\n";
    assert_eq!(read(dir.path(), "a.txt"), spelled);
}

#[test]
fn the_mcp_fix_tool_keeps_lines_with_an_ignore_comment() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.txt"), "a  # rasp-ignore  \nb  \n").unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .arg("mcp")
        .current_dir(dir.path())
        .env("RASP_NO_CACHE", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let requests = concat!(
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"test","version":"1"}}}"#,
        "\n",
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"fix","arguments":{"paths":["a.txt"]}}}"#,
        "\n",
    );
    child
        .stdin
        .take()
        .unwrap()
        .write_all(requests.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    let answers = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(answers.contains(r#""id":2"#), "{answers}");
    assert_eq!(read(dir.path(), "a.txt"), "a  # rasp-ignore  \nb\n");
}
