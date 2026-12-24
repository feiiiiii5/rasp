#![cfg(unix)]

use std::fmt::Write as _;
use std::path::Path;
use std::process::{Command, Output};

const BLOCK: usize = if cfg!(target_os = "macos") { 1024 } else { 512 };

fn rasp_with_files_capped_at(blocks: usize, dir: &Path, args: &str) -> Output {
    Command::new("sh")
        .args([
            "-c",
            &format!("trap '' XFSZ; ulimit -f {blocks}; exec \"$RASP\" {args}"),
        ])
        .current_dir(dir)
        .env("RASP", env!("CARGO_BIN_EXE_rasp"))
        .env("RASP_NO_CACHE", "1")
        .env("NO_COLOR", "1")
        .env("LLVM_PROFILE_FILE", "/dev/null")
        .env_remove("GITHUB_ACTIONS")
        .output()
        .unwrap_or_else(|error| panic!("{error}"))
}

fn text(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

#[test]
fn a_file_that_no_longer_fits_keeps_its_text() {
    let dir = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let root = dir.path();
    std::fs::create_dir_all(root.join(".git")).unwrap_or_else(|error| panic!("{error}"));
    let (mut script, mut style) = (String::new(), String::new());
    for line in 0..2000 {
        _ = writeln!(script, "x{line}={line}");
        _ = writeln!(style, "a{line}{{b:{line}}}");
    }
    for (name, before) in [("a.js", &script), ("a.css", &style)] {
        let path = root.join(name);
        std::fs::write(&path, before).unwrap_or_else(|error| panic!("{error}"));
        let fits_only_the_old_text = before.len().div_ceil(BLOCK) + 1;
        let output =
            rasp_with_files_capped_at(fits_only_the_old_text, root, &format!("fmt {name}"));
        assert_eq!(output.status.code(), Some(2), "{}", text(&output));
        assert!(
            text(&output).contains(&format!("failed {name}")),
            "{}",
            text(&output)
        );
        let after = std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{error}"));
        assert!(
            after == *before,
            "{name} went from {} to {} bytes",
            before.len(),
            after.len()
        );
    }
}
