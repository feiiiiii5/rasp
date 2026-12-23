use std::process::Command;

const PAGE: &str = "```run validate:^a/\\S+$ id:\\d{6}
a
```

```a\\b c\\*d &amp; [\\[e]
a
```

- ~~~a \\d `b`
  a
  ~~~
";

#[test]
fn the_line_that_opens_a_code_block_stays_as_written() {
    let project = tempfile::tempdir().unwrap();
    let path = project.path().join("a.md");
    let source = PAGE.replacen("run validate", "run   validate", 1);
    std::fs::write(&path, source).unwrap();
    for run in ["first", "second"] {
        let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
            .args(["fmt", "--no-cache", "a.md"])
            .current_dir(project.path())
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), PAGE, "{run} run");
    }
}

#[test]
fn a_language_that_starts_like_the_fence_stays_apart_from_it() {
    let project = tempfile::tempdir().unwrap();
    let path = project.path().join("a.md");
    let source = "~~~ ~a `b`\nc\n~~~\n";
    std::fs::write(&path, source).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "--no-cache", "a.md"])
        .current_dir(project.path())
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), source);
}
