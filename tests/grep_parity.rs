use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

fn ripgrep() -> PathBuf {
    if let Some(path) = std::env::var_os("RASP_PARITY_RG") {
        return PathBuf::from(path);
    }
    let name = if cfg!(windows) { "rg.exe" } else { "rg" };
    let mut candidates: Vec<PathBuf> = std::env::var_os("PATH").map_or_default(|paths| {
        std::env::split_paths(&paths)
            .map(|dir| dir.join(name))
            .collect()
    });
    if let Some(home) = std::env::var_os("HOME") {
        candidates.push(Path::new(&home).join(".cargo/bin").join(name));
    }
    candidates
        .into_iter()
        .find(|path| path.is_file())
        .unwrap_or_else(|| panic!("ripgrep must be installed to run the parity tests"))
}

fn write(root: &Path, rel: &str, contents: impl AsRef<[u8]>) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, contents).unwrap();
}

fn gzip(data: &[u8]) -> Vec<u8> {
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(data).unwrap();
    encoder.finish().unwrap()
}

fn fixture(tool_ignore: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir_all(root.join(".git")).unwrap();
    write(root, ".gitignore", "*.log\nbuild/\n!keep.log\n");
    write(root, ".ignore", "ignored_by_dot_ignore.txt\n");
    write(root, ".rgignore", "ignored_by_rgignore.txt\n");
    write(root, "custom.ignore", "*.md\n");
    write(root, tool_ignore, "ignored_by_tool_ignore.txt\n");
    write(
        root,
        "src/main.rs",
        "fn main() {\n    let needle = 1;\n    println!(\"Needle {}\", needle);\n}\n// NEEDLE in a comment\nfn needless() {}\n",
    );
    write(
        root,
        "src/lib.rs",
        "pub fn foo_bar() -> u32 {\n    42\n}\n\npub fn bar_foo() -> u32 {\n    foo_bar() + 1\n}\n",
    );
    write(
        root,
        "src/util.py",
        "def needle():\n    return 'needle'\n\nclass Haystack:\n    pass\n",
    );
    write(
        root,
        "src/app.ts",
        "export const needle = 'x';\nexport function hay() { return needle; }\n",
    );
    write(
        root,
        "src/nested/deep/deeper/leaf.txt",
        "needle at depth four\n",
    );
    write(root, "src/nested/.gitignore", "skip_me.txt\n");
    write(root, "src/nested/skip_me.txt", "needle should be skipped\n");
    write(root, "src/nested/.ignore", "!/override.txt\n");
    write(root, "src/nested/override.txt", "needle override\n");
    write(
        root,
        "docs/README.md",
        "# Title\n\nThe needle is documented here.\nAnother line.\n",
    );
    write(root, "docs/guide.MD", "Upper case extension needle\n");
    write(root, "app.log", "needle in a log\n");
    write(root, "keep.log", "needle kept by negation\n");
    write(root, "build/out.txt", "needle in build output\n");
    write(root, "ignored_by_dot_ignore.txt", "needle dot ignore\n");
    write(root, "ignored_by_rgignore.txt", "needle rgignore\n");
    write(
        root,
        "src/ignored_by_tool_ignore.txt",
        "needle tool ignore\n",
    );
    write(root, "src/kept.txt", "needle kept\n");
    write(root, ".hidden/secret.txt", "needle hidden\n");
    write(root, ".dotfile", "needle dotfile\n");
    write(
        root,
        "unicode.txt",
        "café needle\nnaïve Ünïcödé\nΣίσυφος σίσυφος ΣΊΣΥΦΟΣ\n日本語 needle 漢字\nemoji 😀 needle\nstraße STRASSE\n",
    );
    write(
        root,
        "crlf.txt",
        "first needle\r\nsecond line\r\nthird needle\r\n",
    );
    write(
        root,
        "multi.txt",
        "start block\nneedle line one\nmiddle\nneedle line two\nend block\nfoo\nbar\nbaz\nfoo\nbar\n",
    );
    write(
        root,
        "nul_records.dat",
        b"first needle\x00second\x00third needle\x00".as_slice(),
    );
    write(
        root,
        "words.txt",
        "needle needles needled\nNeedle\nneedle-point\nthe_needle\n",
    );
    write(
        root,
        "tabs.txt",
        "\t\t  indented needle\n    spaced needle\nno indent needle\n",
    );
    write(root, "empty.txt", "");
    write(root, "patterns.txt", "needle\nfoo_bar\n");
    write(root, "replace.txt", "key=value\nname=rasp\nversion=1\n");
    write(root, "big/size_small.txt", "needle small\n");
    write(root, "big/size_large.txt", "needle large\n".repeat(500));
    special_files(root);
    dir
}

fn special_files(root: &Path) {
    write(
        root,
        "binary.bin",
        b"text before needle\n\x00\x01\x02binary needle\nafter\n".as_slice(),
    );
    write(root, "late_binary.dat", {
        let mut data = "needle early\n".repeat(2000).into_bytes();
        data.extend_from_slice(b"\x00needle after nul\n");
        data
    });
    write(root, "huge_line.txt", {
        let mut line = "x".repeat(200_000);
        line.push_str("needle");
        line.push_str(&"y".repeat(50_000));
        line.push('\n');
        line.push_str("short needle line\n");
        line
    });
    write(root, "utf16le.txt", {
        let mut data = vec![0xFF, 0xFE];
        for unit in "utf16 needle\nsecond line\n".encode_utf16() {
            data.extend_from_slice(&unit.to_le_bytes());
        }
        data
    });
    write(
        root,
        "latin1.txt",
        b"cafe\xe9 needle\nna\xefve\n".as_slice(),
    );
    write(
        root,
        "compressed.txt.gz",
        gzip(b"zipped needle\nother\nneedle again\n"),
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::os::unix::fs::symlink(root.join("src"), root.join("link_to_src")).unwrap();
        std::os::unix::fs::symlink(root.join("unicode.txt"), root.join("link_file.txt")).unwrap();
        write(root, "pre.sh", "#!/bin/sh\ntr 'a-z' 'A-Z' < \"$1\"\n");
        std::fs::set_permissions(root.join("pre.sh"), std::fs::Permissions::from_mode(0o755))
            .unwrap();
    }
}

fn command(program: &Path, prefix: &[&str], dir: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(program);
    _ = command
        .args(prefix)
        .args(args)
        .current_dir(dir)
        .env_remove("RIPGREP_CONFIG_PATH")
        .env_remove("NO_COLOR")
        .env("TERM", "dumb");
    command
}

fn execute(mut command: Command, stdin: Option<&[u8]>) -> Output {
    let Some(input) = stdin else {
        return command.stdin(Stdio::null()).output().unwrap();
    };
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    if child.stdin.take().unwrap().write_all(input).is_err() {
        return child.wait_with_output().unwrap();
    }
    child.wait_with_output().unwrap()
}

fn strip_elapsed(line: &str) -> String {
    let mut value: serde_json::Value = serde_json::from_str(line).unwrap();
    if let Some(data) = value.get_mut("data").and_then(|data| data.as_object_mut()) {
        drop(data.remove("elapsed_total"));
        if let Some(stats) = data
            .get_mut("stats")
            .and_then(|stats| stats.as_object_mut())
        {
            drop(stats.remove("elapsed"));
        }
    }
    value.to_string()
}

fn normalize(output: &[u8], args: &[&str]) -> String {
    let revision = regex::Regex::new(r" \(rev [0-9a-f]+\)").unwrap();
    let text = revision
        .replace_all(&String::from_utf8_lossy(output), "")
        .replace('\u{2014}', "-");
    if !args.iter().any(|arg| *arg == "--stats" || *arg == "--json") {
        return text;
    }
    text.lines()
        .filter(|line| line.starts_with('{') || !line.contains("seconds"))
        .map(|line| {
            if line.starts_with('{') {
                strip_elapsed(line)
            } else {
                line.to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

struct Case {
    args: Vec<&'static str>,
    stdin: Option<&'static [u8]>,
    sorted: bool,
}

fn case(args: &[&'static str]) -> Case {
    Case {
        args: args.to_vec(),
        stdin: None,
        sorted: true,
    }
}

fn unsorted(args: &[&'static str]) -> Case {
    Case {
        args: args.to_vec(),
        stdin: None,
        sorted: false,
    }
}

fn piped(args: &[&'static str], input: &'static [u8]) -> Case {
    Case {
        args: args.to_vec(),
        stdin: Some(input),
        sorted: false,
    }
}

fn check(cases: &[Case]) {
    let rg = ripgrep();
    let rasp = PathBuf::from(env!("CARGO_BIN_EXE_rasp"));
    let rg_dir = fixture("src/.rgignore");
    let rasp_dir = fixture("src/.raspignore");
    let mut failures = Vec::new();
    for case in cases {
        let mut args = case.args.clone();
        if case.sorted {
            args = ["--sort", "path"].into_iter().chain(args).collect();
        }
        let separator: &[&str] = if cfg!(windows) && !args.contains(&"--path-separator") {
            &["--path-separator", "/"]
        } else {
            &[]
        };
        let expected = execute(command(&rg, separator, rg_dir.path(), &args), case.stdin);
        let actual = execute(
            command(&rasp, &["grep"], rasp_dir.path(), &args),
            case.stdin,
        );
        let expected_out = normalize(&expected.stdout, &args);
        let actual_out = normalize(&actual.stdout, &args).replace(".raspignore", ".rgignore");
        if expected_out != actual_out || expected.status.code() != actual.status.code() {
            failures.push(format!(
                "args {args:?}\n  rg exit {:?} stdout:\n{expected_out}\n  rasp exit {:?} stdout:\n{actual_out}\n  rasp stderr:\n{}",
                expected.status.code(),
                actual.status.code(),
                String::from_utf8_lossy(&actual.stderr),
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "{} parity failures:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn patterns_and_matching_modes() {
    check(&[
        case(&["needle"]),
        case(&["-e", "needle", "-e", "foo_bar"]),
        case(&["-f", "patterns.txt"]),
        case(&["-f", "patterns.txt", "-e", "Haystack"]),
        case(&["--regexp=needle"]),
        case(&["-i", "NEEDLE"]),
        case(&["--ignore-case", "σίσυφος"]),
        case(&["-S", "needle"]),
        case(&["-S", "Needle"]),
        case(&["--smart-case", "NEEDLE"]),
        case(&["-s", "-i", "Needle"]),
        case(&["--case-sensitive", "Needle"]),
        case(&["-F", "foo_bar()"]),
        case(&["--fixed-strings", "a.b"]),
        case(&["-w", "needle"]),
        case(&["--word-regexp", "foo_bar"]),
        case(&["-x", "needle"]),
        case(&["-x", "Needle"]),
        case(&["--line-regexp", "    42"]),
        case(&["-v", "needle", "src"]),
        case(&["--invert-match", "-c", "needle"]),
        case(&["-U", "needle line one\\nmiddle"]),
        case(&["--multiline", "-c", "foo\\nbar"]),
        case(&["-U", "--multiline-dotall", "start.*end"]),
        case(&["-U", "start.*end"]),
        case(&["-P", "needle(?=s)"]),
        case(&["--pcre2", "(?<!the_)needle\\b", "words.txt"]),
        case(&["--engine", "pcre2", "\\bneedle\\b"]),
        case(&["--engine", "auto", "(needle)\\1"]),
        case(&["--engine", "default", "needle"]),
        case(&["-P", "-U", "start(?s:.*)end"]),
        case(&["(unclosed"]),
        case(&["-F", "(unclosed"]),
        case(&["--no-unicode", "-i", "café"]),
        case(&["--crlf", "needle$"]),
        case(&["needle$", "crlf.txt"]),
        case(&[
            "--dfa-size-limit",
            "10M",
            "--regex-size-limit",
            "10M",
            "needle",
        ]),
        case(&["--regex-size-limit", "1", "needle"]),
        case(&["\\p{Greek}+"]),
        case(&["-i", "STRAẞE|strasse"]),
        case(&["no_such_pattern_anywhere"]),
        case(&["--", "-needle"]),
        case(&["-e", "-point"]),
        case(&["--fixed-strings", "-e", "", "empty.txt"]),
        case(&["", "tabs.txt"]),
    ]);
}

#[test]
fn output_shapes() {
    check(&[
        case(&["-o", "need[a-z]*"]),
        case(&["--only-matching", "-n", "foo|bar"]),
        case(&["-r", "NEEDLE", "needle"]),
        case(&["--replace", "$2=$1", "(\\w+)=(\\w+)", "replace.txt"]),
        case(&[
            "-r",
            "${key}:${value}",
            "(?P<key>\\w+)=(?P<value>\\w+)",
            "replace.txt",
        ]),
        case(&["-o", "-r", "[$0]", "\\d+", "replace.txt"]),
        case(&["-r", "", "needle", "words.txt"]),
        case(&["-A", "1", "needle", "multi.txt"]),
        case(&["-B", "2", "needle", "multi.txt"]),
        case(&["-C", "1", "needle", "multi.txt"]),
        case(&["--context", "3", "-n", "middle", "multi.txt"]),
        case(&["-A", "1", "-B", "1", "foo", "multi.txt"]),
        case(&["--context-separator", "==", "-C", "0", "foo", "multi.txt"]),
        case(&["--no-context-separator", "-A", "0", "foo", "multi.txt"]),
        case(&[
            "--field-context-separator",
            "@",
            "--field-match-separator",
            "#",
            "-n",
            "-C",
            "1",
            "middle",
            "multi.txt",
        ]),
        case(&["-n", "needle"]),
        case(&["-N", "needle"]),
        case(&["--line-number", "--no-line-number", "needle"]),
        case(&["--column", "needle"]),
        case(&["--no-column", "-n", "needle"]),
        case(&["-b", "needle"]),
        case(&["--byte-offset", "-o", "needle", "multi.txt"]),
        case(&["-H", "needle", "multi.txt"]),
        case(&["--with-filename", "--no-filename", "needle"]),
        case(&["-I", "needle"]),
        case(&["--heading", "needle"]),
        case(&["--no-heading", "needle"]),
        case(&["-p", "needle", "src"]),
        case(&["--pretty", "--color", "never", "needle", "src"]),
        case(&["-l", "needle"]),
        case(&["--files-with-matches", "-v", "needle"]),
        case(&["--files-without-match", "needle"]),
        case(&["-c", "needle"]),
        case(&["--count", "-o", "needle"]),
        case(&["--count-matches", "needle"]),
        case(&["--count-matches", "--include-zero", "needle", "src"]),
        case(&["-c", "--include-zero", "needle", "docs"]),
        case(&["-m", "1", "needle"]),
        case(&["--max-count", "2", "-A", "1", "needle", "multi.txt"]),
        case(&["-m", "0", "needle"]),
        case(&["-q", "needle"]),
        case(&["--quiet", "no_such_pattern"]),
        case(&["--vimgrep", "needle"]),
        case(&["--vimgrep", "-o", "need"]),
        case(&["--json", "needle"]),
        case(&["--json", "-C", "1", "needle", "multi.txt"]),
        case(&[
            "--json",
            "needle",
            "binary.bin",
            "latin1.txt",
            "unicode.txt",
        ]),
        case(&["--json", "-r", "X", "needle", "words.txt"]),
        case(&["--stats", "needle"]),
        case(&["--stats", "-l", "needle"]),
        case(&["--stats", "--json", "needle", "src"]),
        case(&["-0", "-l", "needle"]),
        case(&["--null", "-n", "needle", "src"]),
        case(&["--null-data", "needle", "nul_records.dat"]),
        case(&["--null-data", "-c", "second", "nul_records.dat"]),
        case(&["--trim", "needle", "tabs.txt"]),
        case(&["--max-columns", "20", "needle"]),
        case(&["-M", "20", "--max-columns-preview", "needle"]),
        case(&["--max-columns", "10", "-o", "needle", "huge_line.txt"]),
        case(&["--passthru", "needle", "multi.txt"]),
        case(&["--passthrough", "-n", "foo", "multi.txt"]),
        case(&["--line-buffered", "needle"]),
        case(&["--block-buffered", "needle"]),
        case(&["--path-separator", "#", "needle", "src"]),
        case(&["--hyperlink-format", "none", "needle", "src"]),
        case(&["--no-messages", "needle", "does_not_exist"]),
        case(&["needle", "does_not_exist"]),
        case(&["needle", "does_not_exist", "multi.txt"]),
        case(&["--no-ignore-messages", "needle"]),
        case(&["--unrestricted", "--count", "needle"]),
        case(&["needle", "huge_line.txt", "-c"]),
    ]);
}

#[test]
fn colors() {
    check(&[
        case(&["--color", "always", "needle"]),
        case(&[
            "--color=always",
            "--heading",
            "-n",
            "--column",
            "needle",
            "src",
        ]),
        case(&["--color", "ansi", "-C", "1", "needle", "multi.txt"]),
        case(&[
            "--color",
            "always",
            "--colors",
            "match:fg:red",
            "--colors",
            "path:bg:blue",
            "needle",
            "src",
        ]),
        case(&[
            "--color",
            "always",
            "--colors",
            "line:style:bold",
            "--colors",
            "column:fg:0x33,0x66,0xFF",
            "-n",
            "--column",
            "needle",
            "src",
        ]),
        case(&[
            "--color",
            "always",
            "--colors",
            "match:none",
            "needle",
            "src",
        ]),
        case(&[
            "--color",
            "always",
            "--colors",
            "highlight:bg:yellow",
            "needle",
            "multi.txt",
        ]),
        case(&["--color", "always", "--colors", "bogus:fg:red", "needle"]),
        case(&["--color", "never", "needle"]),
        case(&["--color", "auto", "needle"]),
        case(&["--color", "always", "--vimgrep", "needle", "src"]),
        case(&["--color", "always", "-o", "-r", "X", "needle", "words.txt"]),
        case(&[
            "--color",
            "always",
            "--hyperlink-format",
            "file://{host}{path}",
            "needle",
            "src/util.py",
        ]),
    ]);
}

#[test]
fn filtering_and_walking() {
    check(&[
        case(&["--max-depth", "1", "needle"]),
        case(&["-d", "3", "needle"]),
        case(&["--maxdepth", "0", "needle", "src"]),
        case(&["--max-filesize", "100", "needle"]),
        case(&["--max-filesize", "1K", "needle", "big"]),
        case(&["--max-filesize", "1M", "-c", "needle"]),
        case(&["-g", "*.rs", "needle"]),
        case(&["-g", "!*.txt", "needle"]),
        case(&["--glob", "src/**", "--glob", "!*.py", "needle"]),
        case(&["--iglob", "*.md", "needle"]),
        case(&["-g", "*.md", "needle"]),
        case(&["--glob-case-insensitive", "-g", "*.md", "needle"]),
        case(&["-t", "rust", "needle"]),
        case(&["--type", "py", "--type", "ts", "needle"]),
        case(&["-T", "txt", "needle"]),
        case(&["--type-not", "rust", "-T", "py", "needle", "src"]),
        case(&["--type-add", "hay:*.py", "-t", "hay", "needle"]),
        case(&[
            "--type-add",
            "combo:include:rust,py",
            "-t",
            "combo",
            "needle",
        ]),
        case(&[
            "--type-clear",
            "rust",
            "--type-add",
            "rust:*.py",
            "-t",
            "rust",
            "needle",
        ]),
        case(&["-t", "nonexistent_type", "needle"]),
        case(&["--type-list"]),
        case(&["--type-list", "--type-add", "zzz:*.zzz"]),
        case(&["-u", "needle"]),
        case(&["-uu", "needle"]),
        case(&["-uuu", "needle"]),
        case(&["-u", "-u", "-u", "-c", "needle"]),
        case(&["--hidden", "needle"]),
        case(&["--no-hidden", "--hidden", "needle"]),
        case(&["-.", "needle"]),
        case(&["--no-ignore", "needle"]),
        case(&["--no-ignore-dot", "needle"]),
        case(&["--no-ignore-vcs", "needle"]),
        case(&["--no-ignore-parent", "needle"]),
        case(&["--no-ignore-global", "needle"]),
        case(&["--no-ignore-exclude", "needle"]),
        case(&[
            "--no-ignore-files",
            "--ignore-file",
            "custom.ignore",
            "needle",
        ]),
        case(&["--ignore-file", "custom.ignore", "needle"]),
        case(&[
            "--ignore-file-case-insensitive",
            "--ignore-file",
            "custom.ignore",
            "needle",
        ]),
        case(&["--ignore", "--no-ignore", "--ignore", "needle"]),
        case(&["--no-require-git", "needle"]),
        case(&["--require-git", "needle"]),
        case(&["--one-file-system", "needle"]),
        case(&["-L", "needle"]),
        case(&["--follow", "-l", "needle"]),
        case(&["--no-follow", "needle"]),
        case(&["--files"]),
        case(&["--files", "-g", "*.rs"]),
        case(&["--files", "-t", "py", "-uu"]),
        case(&["--files", "--null"]),
        case(&["--files", "src", "docs"]),
        case(&["--files", "--max-depth", "1"]),
        case(&["needle", "src", "docs", "unicode.txt"]),
        case(&["needle", "./src"]),
        case(&["needle", "src/"]),
        case(&["needle", "app.log"]),
        case(&["needle", "src/ignored_by_tool_ignore.txt"]),
        case(&["--no-ignore-dot", "needle", "src"]),
        case(&["--files", "src"]),
        case(&["--no-config", "needle"]),
    ]);
}

#[test]
fn binary_encodings_and_preprocessing() {
    check(&[
        case(&["needle", "binary.bin"]),
        case(&["needle", "late_binary.dat", "-c"]),
        case(&["-c", "needle"]),
        case(&["-a", "needle", "binary.bin"]),
        case(&["--text", "-c", "needle"]),
        case(&["--binary", "needle"]),
        case(&["--binary", "-c", "needle", "late_binary.dat"]),
        case(&["--no-binary", "needle"]),
        case(&["--json", "--binary", "needle", "binary.bin"]),
        case(&["needle", "utf16le.txt"]),
        case(&["-E", "none", "needle", "utf16le.txt"]),
        case(&["--encoding", "utf-16le", "needle", "utf16le.txt"]),
        case(&["-E", "latin1", "cafeé", "latin1.txt"]),
        case(&["-E", "windows-1252", "-o", "cafe.", "latin1.txt"]),
        case(&["--no-encoding", "needle", "latin1.txt"]),
        case(&["-E", "bogus-encoding", "needle"]),
        case(&["cafe\\xE9", "latin1.txt"]),
        case(&["(?-u:cafe\\xE9)", "latin1.txt"]),
        case(&["-z", "needle", "compressed.txt.gz"]),
        case(&["--search-zip", "-c", "needle"]),
        case(&["--no-search-zip", "needle", "compressed.txt.gz"]),
        case(&["--mmap", "needle"]),
        case(&["--no-mmap", "needle"]),
    ]);
}

#[cfg(unix)]
#[test]
fn preprocessors() {
    check(&[
        case(&["--pre", "./pre.sh", "NEEDLE", "src"]),
        case(&["--pre", "./pre.sh", "--pre-glob", "*.py", "NEEDLE", "src"]),
        case(&["--pre", "./pre.sh", "--no-pre", "NEEDLE", "src"]),
        case(&["--pre", "./missing-preprocessor", "needle", "src"]),
    ]);
}

#[test]
fn sorting_threads_and_stdin() {
    check(&[
        unsorted(&["--sort", "path", "needle"]),
        unsorted(&["--sortr", "path", "needle"]),
        unsorted(&["--sort", "none", "-j", "1", "needle"]),
        unsorted(&["--sort-files", "needle"]),
        unsorted(&["--sort", "path", "--files"]),
        unsorted(&["--sortr", "path", "--files"]),
        unsorted(&["--sort", "modified", "-c", "needle", "src/main.rs"]),
        unsorted(&["--sort", "accessed", "-c", "needle", "src/lib.rs"]),
        unsorted(&["--sort", "created", "-c", "needle", "multi.txt"]),
        unsorted(&["--sortr", "modified", "-c", "needle", "words.txt"]),
        unsorted(&["--sort", "bogus", "needle"]),
        unsorted(&["-j", "1", "--sort", "path", "needle"]),
        unsorted(&["--threads", "4", "--sort", "path", "-l", "needle"]),
        piped(&["needle"], b"a needle\nno match\nneedle again\n"),
        piped(&["-n", "-H", "needle"], b"a needle\nno\nneedle\n"),
        piped(&["-c", "needle", "-"], b"needle\nneedle\n"),
        piped(&["--json", "needle"], b"needle\n"),
        piped(&["--label", "custom", "-H", "needle"], b"needle\n"),
        piped(&["-v", "needle"], b"needle\nhay\n"),
        piped(&["--null-data", "needle"], b"x\x00needle\x00y\x00"),
        piped(&["-a", "needle"], b"needle\x00bin\n"),
        piped(&["needle"], b"needle\x00bin\n"),
        piped(&["-U", "a\\nb"], b"a\nb\nc\n"),
        piped(&["-f", "-", "multi.txt"], b"middle\nend\n"),
        piped(&["--files-without-match", "zzz"], b"abc\n"),
        piped(&["nothing"], b"abc\n"),
    ]);
}

#[test]
fn errors_and_special_modes() {
    check(&[
        unsorted(&[]),
        unsorted(&["--no-such-flag", "needle"]),
        unsorted(&["-A"]),
        unsorted(&["-A", "x", "needle"]),
        unsorted(&["--color", "rainbow", "needle"]),
        unsorted(&["--sort", "path", "--sortr", "path", "-c", "needle"]),
        unsorted(&["-h"]),
        unsorted(&["--help"]),
        unsorted(&["--pcre2-version"]),
        unsorted(&["--generate", "man"]),
        unsorted(&["--generate", "complete-bash"]),
        unsorted(&["--generate", "complete-zsh"]),
        unsorted(&["--generate", "complete-fish"]),
        unsorted(&["--generate", "complete-powershell"]),
        unsorted(&["--debug", "--sort", "path", "-c", "needle", "src"]),
        unsorted(&["--trace", "--sort", "path", "-c", "needle", "src"]),
    ]);
}

#[test]
fn version_names_the_rasp_release_and_the_ripgrep_it_matches() {
    let expected = format!("rasp grep {} (ripgrep ", env!("CARGO_PKG_VERSION"));
    for flag in ["-V", "--version"] {
        let out = Command::new(env!("CARGO_BIN_EXE_rasp"))
            .args(["grep", flag])
            .output()
            .unwrap();
        assert!(out.status.success());
        let text = String::from_utf8(out.stdout).unwrap();
        assert!(text.starts_with(&expected), "{flag}: {text}");
    }
}
