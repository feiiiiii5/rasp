use std::process::Command;

fn formatted(source: &str) -> String {
    let project = tempfile::tempdir().unwrap();
    let path = project.path().join("a.md");
    std::fs::write(&path, source).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "--no-cache", "a.md"])
        .current_dir(project.path())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    std::fs::read_to_string(&path).unwrap()
}

#[test]
fn a_code_block_with_an_include_line_stays_as_written() {
    for source in [
        "```python\n--8<-- \"docs/a.py\"\n```\n",
        "```py\n--8<-- 'docs/a.py:part'\nx=1\n```\n",
        "```python\n  -8<- \"a.py\"\n```\n",
        "```python\n;--8<-- \"a.py\"\n```\n",
        "- a\n\n  ```python title=\"a.py\"\n  --8<-- \"a.py\"\n  ```\n",
        "> ```python\n> --8<-- \"a.py\"\n> ```\n",
        "```html\n--8<-- \"a.html\"\n--8<-- \"b.html\"\n```\n",
        "```html\n--8<--\na.html\nb.html\n--8<--\n```\n",
        "```vue\n--8<-- \"a.vue\"\n--8<-- \"b.vue\"\n```\n",
    ] {
        assert_eq!(formatted(source), source, "{source:?}");
    }
}

#[test]
fn other_code_blocks_are_still_formatted() {
    for (source, expected) in [
        (
            "```python\nx=1\n```\n\n```python\n--8<-- \"a.py\"\n```\n\n```python\ny=2\n```\n",
            "```python\nx = 1\n```\n\n```python\n--8<-- \"a.py\"\n```\n\n```python\ny = 2\n```\n",
        ),
        (
            "```python\n# --8<-- [start:a]\nx=1\n# --8<-- [end:a]\n```\n",
            "```python\n# --8<-- [start:a]\nx = 1\n# --8<-- [end:a]\n```\n",
        ),
        (
            "```python\nx=y\nz--8<--w\n```\n",
            "```python\nx = y\nz - -8 < --w\n```\n",
        ),
        ("```python\n--8<--w\n```\n", "```python\n--8 < --w\n```\n"),
    ] {
        assert_eq!(formatted(source), expected, "{source:?}");
    }
}
