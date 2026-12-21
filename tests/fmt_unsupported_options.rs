use std::process::Command;

#[test]
fn each_unsupported_prettier_option_is_reported_once() {
    let dir = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let root = dir
        .path()
        .canonicalize()
        .unwrap_or_else(|error| panic!("{error}"));
    std::fs::create_dir_all(root.join(".git")).unwrap_or_else(|error| panic!("{error}"));
    std::fs::write(
        root.join(".prettierrc"),
        concat!(
            "{\n",
            "  \"plugins\": [\"prettier-plugin-x\"],\n",
            "  \"parser\": \"php\",\n",
            "  \"overrides\": [\n",
            "    { \"files\": \"*.json\", \"options\": { \"plugins\": [\"y\"] } },\n",
            "    { \"files\": \"c.js\", \"options\": { \"parser\": \"glimmer\" } }\n",
            "  ]\n",
            "}\n",
        ),
    )
    .unwrap_or_else(|error| panic!("{error}"));
    std::fs::write(root.join("a.js"), "a = 1;\n").unwrap_or_else(|error| panic!("{error}"));
    std::fs::write(root.join("c.js"), "c   =  1\n").unwrap_or_else(|error| panic!("{error}"));
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "--check", "."])
        .current_dir(&root)
        .env("NO_COLOR", "1")
        .output()
        .unwrap_or_else(|error| panic!("{error}"));
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    for warning in [
        "option `plugins` is not supported",
        "option `parser` has an invalid value \"php\"",
        "c.js is set to prettier's `glimmer` parser, which rasp does not support",
    ] {
        let warnings = text.lines().filter(|line| line.contains(warning)).count();
        assert_eq!(warnings, 1, "{warning}:\n{text}");
    }
    assert!(!text.contains("`parser` is not supported"), "{text}");
    assert_eq!(output.status.code(), Some(0), "{text}");
}
