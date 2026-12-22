use std::io::Write as _;
use std::path::Path;
use std::process::{Command, Output, Stdio};

fn utf16_with_bom(text: &str) -> Vec<u8> {
    [0xFF, 0xFE]
        .into_iter()
        .chain(text.encode_utf16().flat_map(u16::to_le_bytes))
        .collect()
}

fn rasp(root: &Path, args: &[&str], stdin: Option<&[u8]>) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(args)
        .current_dir(root)
        .env_remove("GITHUB_ACTIONS")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut pipe = child.stdin.take().unwrap();
    pipe.write_all(stdin.unwrap_or_default()).unwrap();
    drop(pipe);
    child.wait_with_output().unwrap()
}

fn printed(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

#[test]
fn a_utf16_markdown_file_is_skipped_with_a_warning_and_the_run_goes_on() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    std::fs::create_dir_all(root.join(".git")).unwrap();
    let readme = utf16_with_bom("# Title\n\nSome   text.\n");
    std::fs::write(root.join("README.md"), &readme).unwrap();
    std::fs::write(root.join("notes.md"), "# Notes\n\nfine\n").unwrap();
    std::fs::write(root.join("app.js"), "const a=1\n").unwrap();
    let warning = "README.md could not be read as UTF-8 text, so it was left unformatted";

    let check = rasp(&root, &["fmt", "--check"], None);
    let text = printed(&check);
    assert_eq!(check.status.code(), Some(1), "{text}");
    assert!(text.contains("app.js"), "{text}");
    assert_eq!(text.matches(warning).count(), 1, "{text}");
    assert!(
        !text.contains("stream did not contain valid UTF-8"),
        "{text}"
    );

    let write = rasp(&root, &["fmt"], None);
    let text = printed(&write);
    assert_eq!(write.status.code(), Some(0), "{text}");
    assert_eq!(std::fs::read(root.join("README.md")).unwrap(), readme);
    assert_eq!(
        std::fs::read_to_string(root.join("app.js")).unwrap(),
        "const a = 1;\n"
    );

    let piped = rasp(
        &root,
        &["fmt", "--stdin-filepath", "README.md"],
        Some(&readme),
    );
    assert_eq!(piped.status.code(), Some(0), "{}", printed(&piped));
    assert_eq!(piped.stdout, readme);
    assert!(
        String::from_utf8_lossy(&piped.stderr).contains(warning),
        "{}",
        printed(&piped)
    );
}

#[test]
fn a_utf8_file_with_a_nul_byte_is_skipped_with_a_warning_that_names_the_nul_byte() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    std::fs::create_dir_all(root.join(".git")).unwrap();
    let source = "const a=\"x\0y\"\n";
    std::fs::write(root.join("app.js"), source).unwrap();
    std::fs::write(root.join("run.sh"), "echo   'a\0b'\n").unwrap();
    std::fs::write(root.join("ok.js"), "const b=1\n").unwrap();

    let write = rasp(&root, &["fmt"], None);
    let text = printed(&write);
    assert_eq!(write.status.code(), Some(0), "{text}");
    for name in ["app.js", "run.sh"] {
        let warning = format!("{name} contains a NUL byte, so it was left unformatted");
        assert_eq!(text.matches(&warning).count(), 1, "{text}");
    }
    assert!(!text.contains("UTF-8"), "{text}");
    assert_eq!(
        std::fs::read_to_string(root.join("app.js")).unwrap(),
        source
    );
    assert_eq!(
        std::fs::read_to_string(root.join("ok.js")).unwrap(),
        "const b = 1;\n"
    );
}
