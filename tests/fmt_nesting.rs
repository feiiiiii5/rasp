use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const TOO_DEEP: &str = "nested more than 1000 levels deep, too deep to format";

fn project(files: &[(&str, String)]) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    std::fs::create_dir_all(root.join(".git")).unwrap();
    for (rel, text) in files {
        std::fs::write(root.join(rel), text).unwrap();
    }
    (dir, root)
}

fn run(root: &Path, args: &[&str], env: &[(&str, &str)], stdin: Option<&str>) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(args)
        .envs(env.iter().copied())
        .current_dir(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    input
        .write_all(stdin.unwrap_or_default().as_bytes())
        .unwrap();
    drop(input);
    child.wait_with_output().unwrap()
}

fn rasp(root: &Path, args: &[&str]) -> Output {
    run(root, args, &[], None)
}

fn printed(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

fn indented(depth: usize, unit: &str, line: &str, last: &str) -> String {
    (0..depth).fold(String::new(), |mut text, level| {
        text.push_str(&unit.repeat(level));
        text.push_str(line);
        text.push('\n');
        text
    }) + &unit.repeat(depth)
        + last
}

fn nested(depth: usize) -> Vec<(&'static str, String)> {
    let wrap = |open: &str, inner: &str, close: &str| {
        format!("{}{inner}{}", open.repeat(depth), close.repeat(depth))
    };
    vec![
        ("styles.css", wrap("a{", "color:red;", "}") + "\n"),
        ("styles.scss", wrap("a{", "color:red;", "}") + "\n"),
        ("quotes.md", format!("{} x\n", ">".repeat(depth))),
        ("list.md", indented(depth - 1, "  ", "- x", "- x\n")),
        (
            "loops.js",
            format!("let c = 0;\n{}c++;\n", "for (;;) ".repeat(depth)),
        ),
        (
            "ternary.js",
            format!("x = {}c;\n", "a ? b : ".repeat(depth)),
        ),
        ("arrays.ts", format!("x = {};\n", wrap("[", "1", "]"))),
        ("data.json", wrap("[", "", "]") + "\n"),
        ("page.html", wrap("<div>", "x", "</div>") + "\n"),
        (
            "page.vue",
            format!(
                "<template>{}x{}</template>\n",
                "<div>".repeat(depth - 1),
                "</div>".repeat(depth - 1)
            ),
        ),
        ("page.svelte", wrap("{#if a}", "x", "{/if}") + "\n"),
        ("config.yaml", indented(depth, "  ", "a:", "b: 1\n")),
        ("seq.yaml", format!("{}x\n", "- ".repeat(depth))),
        ("data.toml", format!("a = {}\n", wrap("[", "1", "]"))),
    ]
}

fn assert_reported_and_untouched(root: &Path, files: &[(&str, String)], text: &str) {
    for (rel, original) in files {
        assert!(
            text.lines()
                .any(|line| line.starts_with(&format!("failed {rel} ")) && line.ends_with(TOO_DEEP)),
            "{rel} not reported in {text}"
        );
        assert_eq!(
            &std::fs::read_to_string(root.join(rel)).unwrap(),
            original,
            "{rel} was rewritten"
        );
    }
}

fn yaml_structure(text: &str) -> Vec<(usize, String)> {
    let mut widths: Vec<usize> = Vec::new();
    text.lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            let content = line.trim_start();
            let width = line.len() - content.len();
            while widths.last().is_some_and(|&last| last > width) {
                widths.truncate(widths.len() - 1);
            }
            if widths.last().is_none_or(|&last| last < width) {
                widths.push(width);
            }
            (widths.len(), content.to_owned())
        })
        .collect()
}

fn without_whitespace(text: &str) -> String {
    let compact: Vec<char> = text.chars().filter(|c| !c.is_whitespace()).collect();
    compact
        .iter()
        .zip(compact.iter().skip(1).map(Some).chain([None]))
        .filter(|(c, next)| !(**c == ',' && next.is_some_and(|n| matches!(n, ']' | '}' | ')'))))
        .map(|(c, _)| *c)
        .collect()
}

fn assert_same_content(root: &Path, files: &[(&str, String)]) {
    let changed: Vec<&str> = files
        .iter()
        .filter(|(rel, original)| {
            let formatted = std::fs::read_to_string(root.join(rel)).unwrap();
            if Path::new(rel).extension().is_some_and(|ext| ext == "yaml") {
                yaml_structure(&formatted) != yaml_structure(original)
            } else {
                without_whitespace(&formatted) != without_whitespace(original)
            }
        })
        .map(|(rel, _)| *rel)
        .collect();
    assert!(changed.is_empty(), "formatting changed {changed:?}");
}

fn generate(count: usize, line: impl Fn(usize) -> String) -> String {
    (0..count).fold(String::new(), |mut text, index| {
        text.push_str(&line(index));
        text
    })
}

#[test]
fn every_language_formats_1000_levels_and_rejects_1001() {
    let files = nested(1000);
    let (_dir, root) = project(&files);
    let output = rasp(&root, &["fmt", "."]);
    assert!(output.status.success(), "{}", printed(&output));
    assert_same_content(&root, &files);
    let again = rasp(&root, &["fmt", "--check", "."]);
    assert!(again.status.success(), "{}", printed(&again));

    let files = nested(1001);
    let (_dir, root) = project(&files);
    let output = run(
        &root,
        &["fmt", "--check", "."],
        &[("RAYON_NUM_THREADS", "1")],
        None,
    );
    let text = printed(&output);
    assert_eq!(output.status.code(), Some(2), "{text}");
    assert_reported_and_untouched(&root, &files, &text);
}

#[test]
fn formatted_files_above_500_levels_pass_the_next_check_at_any_tab_width() {
    for tab_width in [2, 4] {
        let files = nested(600);
        let mut all = files.clone();
        all.push((".prettierrc", format!("tabWidth: {tab_width}\n")));
        let (_dir, root) = project(&all);
        let output = rasp(&root, &["fmt", "."]);
        assert!(output.status.success(), "{}", printed(&output));
        assert_same_content(&root, &files);
        let again = rasp(&root, &["fmt", "--check", "."]);
        assert!(
            again.status.success(),
            "tabWidth {tab_width}: {}",
            printed(&again)
        );
    }
}

#[test]
fn files_nested_too_deep_are_errors_and_the_rest_still_formats() {
    let (large, files): (Vec<_>, Vec<_>) = nested(5000)
        .into_iter()
        .partition(|(_, text)| text.len() > 10 * 1024 * 1024);
    let mut all = files.clone();
    all.extend(large.iter().cloned());
    all.push(("messy.json", "{\"a\":1,\n\"b\":[1,2]}\n".to_owned()));
    let (_dir, root) = project(&all);
    let output = rasp(&root, &["fmt", "."]);
    let text = printed(&output);
    assert_eq!(output.status.code(), Some(2), "{text}");
    assert!(!text.contains("overflowed"), "{text}");
    assert!(
        text.contains(&format!("{} files could not be formatted", files.len())),
        "{text}"
    );
    assert_reported_and_untouched(&root, &files, &text);
    for (rel, original) in &large {
        assert!(
            text.lines().any(
                |line| line.starts_with(&format!("warning: skipped {rel}: "))
                    && line.ends_with("over the 10 MiB limit")
            ),
            "{rel} not skipped in {text}"
        );
        assert_eq!(&std::fs::read_to_string(root.join(rel)).unwrap(), original);
    }
    assert_eq!(
        std::fs::read_to_string(root.join("messy.json")).unwrap(),
        "{ \"a\": 1, \"b\": [1, 2] }\n"
    );
}

#[test]
fn too_deep_input_fails_on_stdin_with_a_range_and_when_listing_differences() {
    let deep = format!("{}{}\n", "[".repeat(5000), "]".repeat(5000));
    let (_dir, root) = project(&[
        ("deep.json", deep.clone()),
        ("messy.json", "{\"a\":1}\n".to_owned()),
    ]);

    let output = run(
        &root,
        &["fmt", "--stdin-filepath", "deep.json"],
        &[],
        Some(&deep),
    );
    let text = printed(&output);
    assert_eq!(output.status.code(), Some(2), "{text}");
    assert!(output.stdout.is_empty(), "{text}");
    assert!(text.contains(TOO_DEEP), "{text}");

    let output = rasp(&root, &["fmt", "--range", "1-1", "deep.json"]);
    let text = printed(&output);
    assert_eq!(output.status.code(), Some(2), "{text}");
    assert!(text.contains(TOO_DEEP), "{text}");
    assert_eq!(
        std::fs::read_to_string(root.join("deep.json")).unwrap(),
        deep
    );

    let output = rasp(
        &root,
        &["fmt", "--list-different", "deep.json", "messy.json"],
    );
    let text = printed(&output);
    assert_eq!(output.status.code(), Some(2), "{text}");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "messy.json\n");
    assert!(text.contains(TOO_DEEP), "{text}");
    assert_eq!(
        std::fs::read_to_string(root.join("deep.json")).unwrap(),
        deep
    );
}

#[test]
fn python_files_nested_too_deep_are_skipped_and_the_rest_formats() {
    let brackets = format!("x = {}1{}\n", "[".repeat(15000), "]".repeat(15000));
    let blocks = indented(1001, "    ", "if a:", "pass\n");
    let (_dir, root) = project(&[
        ("brackets.py", brackets.clone()),
        ("blocks.py", blocks.clone()),
        ("messy.py", "x=1\n".to_owned()),
    ]);
    let latin1 = b"# Men\xfa\n\n```python\nx=1\n```\n";
    std::fs::write(root.join("notes.md"), latin1).unwrap();
    let output = rasp(&root, &["fmt", "."]);
    let text = printed(&output);
    assert_eq!(output.status.code(), Some(2), "{text}");
    for rel in ["brackets.py", "blocks.py"] {
        assert!(
            text.contains(&format!("error: Failed to format {rel}: {TOO_DEEP}")),
            "{rel} not reported in {text}"
        );
    }
    assert_eq!(
        std::fs::read_to_string(root.join("brackets.py")).unwrap(),
        brackets
    );
    assert_eq!(
        std::fs::read_to_string(root.join("blocks.py")).unwrap(),
        blocks
    );
    assert_eq!(
        std::fs::read_to_string(root.join("messy.py")).unwrap(),
        "x = 1\n"
    );
    assert_eq!(std::fs::read(root.join("notes.md")).unwrap(), latin1);

    let output = rasp(&root, &["fmt", "brackets.py"]);
    assert_eq!(output.status.code(), Some(2), "{}", printed(&output));
}

#[test]
fn cached_depth_checks_follow_edits() {
    let deep = format!("x = {}1{}\n", "[".repeat(15000), "]".repeat(15000));
    let (_dir, root) = project(&[("deep.py", deep.clone()), ("ok.py", "y=2\n".to_owned())]);
    let cache = tempfile::tempdir().unwrap();
    let cached = |args: &[&str]| {
        run(
            &root,
            args,
            &[("RASP_CACHE_DIR", cache.path().to_str().unwrap())],
            None,
        )
    };

    for _ in 0..2 {
        let output = cached(&["fmt", "--check", "."]);
        let text = printed(&output);
        assert_eq!(output.status.code(), Some(2), "{text}");
        assert!(
            text.contains(&format!("error: Failed to format deep.py: {TOO_DEEP}")),
            "{text}"
        );
        assert!(!text.contains("invalid-syntax"), "{text}");
    }

    std::fs::write(root.join("deep.py"), "x=1\n").unwrap();
    let output = cached(&["fmt", "."]);
    assert_eq!(output.status.code(), Some(0), "{}", printed(&output));
    assert_eq!(
        std::fs::read_to_string(root.join("deep.py")).unwrap(),
        "x = 1\n"
    );
    assert_eq!(
        std::fs::read_to_string(root.join("ok.py")).unwrap(),
        "y = 2\n"
    );

    std::fs::write(root.join("deep.py"), &deep).unwrap();
    let output = cached(&["fmt", "."]);
    let text = printed(&output);
    assert_eq!(output.status.code(), Some(2), "{text}");
    assert!(
        text.contains(&format!("error: Failed to format deep.py: {TOO_DEEP}")),
        "{text}"
    );
    assert_eq!(std::fs::read_to_string(root.join("deep.py")).unwrap(), deep);
}

#[test]
#[cfg(target_os = "linux")]
fn formatting_stops_with_an_error_when_large_stacks_cannot_be_allocated() {
    let (_dir, root) = project(&[("a.json", "{\"a\":1}\n".to_owned())]);
    let output = Command::new("sh")
        .arg("-c")
        .arg(r#"ulimit -v 2000000 && exec "$0" fmt ."#)
        .arg(env!("CARGO_BIN_EXE_rasp"))
        .env("RAYON_NUM_THREADS", "64")
        .current_dir(&root)
        .output()
        .unwrap();
    let text = printed(&output);
    assert_eq!(output.status.code(), Some(2), "{text}");
    assert!(
        text.contains("cannot start formatter threads with 64 MiB stacks"),
        "{text}"
    );
    assert_eq!(
        std::fs::read_to_string(root.join("a.json")).unwrap(),
        "{\"a\":1}\n"
    );
}

#[test]
fn ordinary_files_from_the_review_still_format() {
    let rows = generate(1001, |i| format!("| Vec<T{i}> | a list |\n"));
    let fixes = generate(1001, |i| format!("- Fix Option<T> handling in case {i}\n"));
    let comparisons = (0..1100)
        .map(|i| format!("a{i} < b{i}"))
        .collect::<Vec<_>>()
        .join(" && ");
    let steps = generate(1001, |i| format!("  {}- step{i}\n", " ".repeat(i)));
    let (_dir, root) = project(&[
        ("table.md", format!("| type | kind |\n| - | - |\n{rows}")),
        ("changes.md", fixes),
        ("compare.js", format!("x = {comparisons};\n")),
        ("ci.yaml", format!("script: |-\n{steps}after: 1\n")),
    ]);
    let output = rasp(&root, &["fmt", "."]);
    assert!(output.status.success(), "{}", printed(&output));
}

#[test]
fn brackets_in_a_recorded_yaml_body_are_no_nesting() {
    let single = "  {[(''\n".repeat(1001);
    let double = "    {[(\\\"\\n\\\n".repeat(1001);
    let (_dir, root) = project(&[
        ("tag.yaml", format!("a: !!python/unicode '{single}  '\n")),
        ("anchor.yaml", format!("a: &b !c '{single}  '\nd: *b\n")),
        ("map.yaml", format!("a: {{ b: \"{double}    \" }}\n")),
        ("list.yaml", format!("a: [!c \"{double}    \"]\n")),
    ]);
    let output = rasp(&root, &["fmt", "."]);
    let text = printed(&output);
    assert!(output.status.success(), "{text}");
    assert!(!text.contains(TOO_DEEP), "{text}");
}

#[test]
fn chains_that_overflowed_before_are_reported_without_aborting() {
    let labels = generate(70_000, |i| format!("l{i}: "));
    let files = vec![
        ("labels.js", format!("{labels}x;\n")),
        (
            "emphasis.md",
            format!("{} b{}\n", "*a ".repeat(100_000), " a*".repeat(100_000)),
        ),
    ];
    let (_dir, root) = project(&files);
    let output = rasp(&root, &["fmt", "."]);
    let text = printed(&output);
    assert_eq!(output.status.code(), Some(2), "{text}");
    assert_reported_and_untouched(&root, &files, &text);

    let (_dir, root) = project(&[
        ("nots.py", format!("x = {}a\n", "not ".repeat(30_000))),
        ("negated.py", format!("x = {}a\n", "-".repeat(30_000))),
        ("subscripts.py", format!("x = a{}\n", "[0]".repeat(100_000))),
        ("calls.py", format!("x = f{}\n", "()".repeat(100_000))),
    ]);
    let output = rasp(&root, &["fmt", "."]);
    let text = printed(&output);
    assert_eq!(output.status.code(), Some(2), "{text}");
    for rel in ["nots.py", "negated.py", "subscripts.py", "calls.py"] {
        assert!(
            text.contains(&format!("error: Failed to format {rel}: {TOO_DEEP}")),
            "{rel} not reported in {text}"
        );
    }
}

#[test]
#[cfg(target_os = "linux")]
fn an_explicit_thread_count_is_capped_at_64() {
    let (_dir, root) = project(&[("a.json", "{\"a\":1}\n".to_owned())]);
    let output = Command::new("sh")
        .arg("-c")
        .arg(r#"ulimit -v 16000000 && exec "$0" fmt ."#)
        .arg(env!("CARGO_BIN_EXE_rasp"))
        .env("RAYON_NUM_THREADS", "100000")
        .current_dir(&root)
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", printed(&output));
    assert_eq!(
        std::fs::read_to_string(root.join("a.json")).unwrap(),
        "{ \"a\": 1 }\n"
    );
}

#[test]
fn python_shapes_that_overflow_ruffs_stack_are_reported_before_ruff_runs() {
    let depth = 100_000;
    let mut fstring = "1".to_owned();
    for _ in 0..depth {
        fstring = format!("f\"{{{fstring}}}\"");
    }
    let shapes = [
        ("attributes.py", format!("x = a{}\n", ".b".repeat(depth))),
        (
            "braces.py",
            format!("x = {}1{}\n", "{".repeat(depth), "}".repeat(depth)),
        ),
        (
            "calls.py",
            format!("x = {}{}\n", "f(".repeat(depth), ")".repeat(depth)),
        ),
        ("methods.py", format!("x = a{}\n", ".b()".repeat(depth))),
        ("lambdas.py", format!("x = {}1\n", "lambda: ".repeat(depth))),
        ("subscripts.py", format!("x = a{}\n", "[0]".repeat(depth))),
        ("fstrings.py", format!("x = {fstring}\n")),
        ("nots.py", format!("x = {}y\n", "not ".repeat(depth))),
        ("unary.py", format!("x = {}1\n", "-~+".repeat(33_334))),
    ];
    let (_dir, root) = project(&shapes);
    for args in [&["fmt", "--check", "."][..], &["fmt", "."]] {
        let output = rasp(&root, args);
        let text = printed(&output);
        assert_eq!(output.status.code(), Some(2), "{args:?}: {text}");
        assert!(!text.contains("overflowed its stack"), "{args:?}: {text}");
        for (rel, source) in &shapes {
            assert!(
                text.contains(&format!("error: Failed to format {rel}: {TOO_DEEP}")),
                "{args:?}: {rel} not reported in {text}"
            );
            assert_eq!(&std::fs::read_to_string(root.join(rel)).unwrap(), source);
        }
    }
}
