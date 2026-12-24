use std::path::Path;
use std::process::{Command, Output, Stdio};

fn write(root: &Path, files: &[(&str, &str)]) {
    for (rel, text) in files {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
}

fn loc(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rasp"))
        .arg("loc")
        .args(args)
        .current_dir(root)
        .env("NO_COLOR", "1")
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

fn stdout(output: &Output) -> String {
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn rows(table: &str) -> Vec<(String, usize)> {
    table
        .lines()
        .filter_map(|line| {
            let mut cells = line.split_whitespace();
            let name = cells.next()?;
            if !["Rust", "Python", "TOML", "Markdown"].contains(&name) {
                return None;
            }
            let code = cells.nth(2)?.parse().ok()?;
            Some((name.to_owned(), code))
        })
        .collect()
}

fn names(table: &str) -> Vec<String> {
    rows(table).into_iter().map(|(name, _)| name).collect()
}

fn three_languages() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        &[
            (
                "a.rs",
                "fn a() {}\nfn b() {}\nfn c() {}\nfn d() {}\nfn e() {}\n",
            ),
            ("b.py", "x = 1\ny = 2\nz = 3\n"),
            ("c.toml", "k = 1\n"),
        ],
    );
    dir
}

#[test]
fn sort_orders_languages_by_code_descending_and_rsort_ascending() {
    let dir = three_languages();
    let sorted = stdout(&loc(dir.path(), &["--sort", "code"]));
    assert_eq!(
        rows(&sorted),
        [
            ("Rust".to_owned(), 5),
            ("Python".to_owned(), 3),
            ("TOML".to_owned(), 1)
        ],
        "{sorted}"
    );
    let reversed = stdout(&loc(dir.path(), &["--rsort", "code"]));
    assert_eq!(names(&reversed), ["TOML", "Python", "Rust"], "{reversed}");
}

#[test]
fn sort_conflicts_with_rsort() {
    let dir = three_languages();
    let output = loc(dir.path(), &["--sort", "code", "--rsort", "code"]);
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("cannot be used with"),
        "{output:?}"
    );
}

#[test]
fn compact_folds_embedded_languages_into_their_parent() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        &[
            ("README.md", "# Title\n\n```rust\nfn x() {}\n```\n"),
            ("main.rs", "fn main() {}\n"),
        ],
    );
    let full = stdout(&loc(dir.path(), &[]));
    assert!(full.contains("|- Rust"), "{full}");
    assert!(full.contains("(Total)"), "{full}");
    let compact = stdout(&loc(dir.path(), &["--compact"]));
    assert!(!compact.contains("|- Rust"), "{compact}");
    assert!(!compact.contains("(Total)"), "{compact}");
    assert_eq!(names(&compact), ["Markdown", "Rust"], "{compact}");
}

#[test]
fn columns_widens_the_table() {
    let dir = three_languages();
    let width = |table: &str| table.lines().nth(1).unwrap().chars().count();
    let default = stdout(&loc(dir.path(), &[]));
    let wide = stdout(&loc(dir.path(), &["--columns", "100"]));
    assert_eq!(width(&default), 80, "{default}");
    assert_eq!(width(&wide), 99, "{wide}");
    let narrow = stdout(&loc(dir.path(), &["--columns", "10"]));
    assert_eq!(width(&narrow), 80, "{narrow}");
}

#[test]
fn languages_lists_every_supported_language_with_extensions() {
    let dir = tempfile::tempdir().unwrap();
    let table = stdout(&loc(dir.path(), &["--languages"]));
    assert!(table.contains("Extensions"), "{table}");
    let rust = table
        .lines()
        .find(|line| line.split_whitespace().nth(1) == Some("Rust"))
        .unwrap_or_else(|| panic!("{table}"));
    assert!(rust.contains("rs"), "{rust}");
    assert!(table.lines().count() > 200, "{table}");
}

#[test]
fn input_merges_an_earlier_json_report_into_the_count() {
    let earlier = three_languages();
    let report = stdout(&loc(earlier.path(), &["--output", "json"]));
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        &[
            ("prior.json", report.as_str()),
            ("d.py", "def f():\n    return 1\n"),
        ],
    );
    let merged = stdout(&loc(dir.path(), &["--input", "prior.json", "d.py"]));
    assert_eq!(
        rows(&merged),
        [
            ("Python".to_owned(), 5),
            ("Rust".to_owned(), 5),
            ("TOML".to_owned(), 1)
        ],
        "{merged}"
    );
}

#[test]
fn input_that_is_not_a_report_fails_with_exit_one() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), &[("bad.json", "not json")]);
    for input in ["bad.json", "missing.json"] {
        let output = loc(dir.path(), &["--input", input]);
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr)
                .contains(&format!("Failed to parse input file: {input}")),
            "{output:?}"
        );
    }
}

#[test]
fn a_missing_path_fails_with_exit_one() {
    let dir = three_languages();
    let output = loc(dir.path(), &["nowhere"]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("Error: 'nowhere' not found."),
        "{output:?}"
    );
}

#[test]
fn config_keys_count_doc_strings_as_comments_and_ignored_files() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        &[
            (".git/HEAD", "ref: refs/heads/main\n"),
            (".gitignore", "vendor/\n"),
            (
                "app.py",
                "def f():\n    \"\"\"\n    doc\n    \"\"\"\n    return 1\n",
            ),
            ("vendor/lib.py", "x = 1\n"),
        ],
    );
    let python = |table: &str| -> Vec<usize> {
        let line = table
            .lines()
            .find(|line| line.trim_start().starts_with("Python"))
            .unwrap_or_else(|| panic!("{table}"));
        line.split_whitespace()
            .skip(1)
            .map(|n| n.parse().unwrap())
            .collect()
    };
    let plain = stdout(&loc(dir.path(), &[]));
    assert_eq!(python(&plain), [1, 5, 5, 0, 0], "{plain}");
    write(
        dir.path(),
        &[(
            "rasp.toml",
            "[loc]\ntreat_doc_strings_as_comments = true\nno_ignore_vcs = true\nsort = \"code\"\n",
        )],
    );
    let configured = stdout(&loc(dir.path(), &[]));
    assert_eq!(python(&configured), [2, 6, 3, 3, 0], "{configured}");
}

#[test]
fn an_invalid_loc_config_value_names_the_key() {
    let dir = three_languages();
    write(dir.path(), &[("rasp.toml", "[loc]\nsort = \"bogus\"\n")]);
    let output = loc(dir.path(), &[]);
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("Unsupported sorting option: bogus in [loc.sort]"),
        "{stderr}"
    );
}

#[cfg(unix)]
#[test]
fn a_closed_stdout_ends_quietly_with_success() {
    let dir = tempfile::tempdir().unwrap();
    for args in [&["loc", "--languages"][..], &["rules", "--json"][..]] {
        let mut child = Command::new(env!("CARGO_BIN_EXE_rasp"))
            .args(args)
            .current_dir(dir.path())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        drop(child.stdout.take());
        let output = child.wait_with_output().unwrap();
        assert_eq!(output.status.code(), Some(0), "rasp {args:?}: {output:?}");
        assert_eq!(String::from_utf8_lossy(&output.stderr), "", "rasp {args:?}");
    }
}

#[test]
fn a_script_after_an_odd_quote_counts_as_a_script() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        &[(
            "page.html",
            "5\" wide\n<script type=\"text/javascript\">\nvar a = 1;\n\n// note\nvar b = 2;\n</script>\n",
        )],
    );
    let table = stdout(&loc(dir.path(), &[]));
    let script = table
        .lines()
        .find(|line| line.contains("JavaScript"))
        .unwrap_or_else(|| panic!("{table}"));
    let counts: Vec<&str> = script.split_whitespace().rev().take(5).collect();
    assert_eq!(counts, ["1", "1", "3", "5", "1"], "{table}");
}
