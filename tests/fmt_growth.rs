#![cfg(feature = "js")]

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const LIMIT: Duration = Duration::from_secs(90);

fn project(files: &[(&str, &str)]) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    std::fs::create_dir_all(root.join(".git")).unwrap();
    for (rel, text) in files {
        std::fs::write(root.join(rel), text).unwrap();
    }
    (dir, root)
}

fn repeated(count: usize, item: impl Fn(usize) -> String) -> String {
    (0..count).map(item).collect()
}

fn assert_formats_in_time(name: &str, text: &str) {
    let (_dir, root) = project(&[(name, text)]);
    let formatted = finish_in_time(&root, name, &["fmt", "."]);
    assert!(formatted.0, "{name}: {}", formatted.1);
    let after = std::fs::read_to_string(root.join(name)).unwrap();
    let content = |text: &str| -> usize { text.bytes().filter(u8::is_ascii_alphanumeric).count() };
    assert_eq!(content(&after), content(text), "{name} lost or gained text");
    let checked = finish_in_time(&root, name, &["fmt", "--check", "."]);
    assert!(checked.0, "{name}: {}", checked.1);
}

fn finish_in_time(root: &Path, name: &str, args: &[&str]) -> (bool, String) {
    let log = std::fs::File::create(root.join(".git/log")).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(args)
        .env("RASP_NO_CACHE", "1")
        .current_dir(root)
        .stdin(Stdio::null())
        .stdout(Stdio::from(log.try_clone().unwrap()))
        .stderr(Stdio::from(log))
        .spawn()
        .unwrap();
    let started = Instant::now();
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            let printed = std::fs::read(root.join(".git/log")).unwrap();
            return (
                status.success(),
                String::from_utf8_lossy(&printed).into_owned(),
            );
        }
        if started.elapsed() > LIMIT {
            child.kill().unwrap();
            _ = child.wait().unwrap();
            panic!("rasp {} takes over {LIMIT:?} on {name}", args.join(" "));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn long_json_formats_in_linear_time() {
    let objects = repeated(20_000, |at| format!("{{\"id\":{at},\"v\":[1,2,{at}]}},"));
    assert_formats_in_time("objects.json", &format!("[{objects}null]"));
    let numbers = repeated(200_000, |at| format!("{at},"));
    assert_formats_in_time("numbers.json", &format!("[{numbers}0]"));
    let text = "word \\n ".repeat(500_000);
    assert_formats_in_time("text.json", &format!("{{\"a\":\"{text}\"}}"));
}

#[test]
fn long_go_formats_in_linear_time() {
    let links = repeated(40_000, |at| format!(".b{at}(1)"));
    assert_formats_in_time("chain.go", &format!("package a\n\nvar x = a{links}\n"));
    let items = repeated(100_000, |at| format!("{at},"));
    assert_formats_in_time(
        "list.go",
        &format!("package a\n\nvar x = []int{{{items}}}\n"),
    );
    let runs = repeated(40_000, |at| format!("\t\"m{at}b\" // c\n\t\"m{at}a\"\n\n"));
    assert_formats_in_time("imports.go", &format!("package a\n\nimport (\n{runs})\n"));
}

#[test]
fn long_yaml_with_a_comment_on_every_line_formats_in_linear_time() {
    let lines = repeated(200_000, |at| format!("k{at}: 1 # x\n"));
    assert_formats_in_time("comments.yaml", &lines);
}
