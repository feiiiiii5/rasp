#![cfg(feature = "js")]

use std::process::Command;

const UTILITY: &str = r#"@utility text-* {
  font-size: --value(--text-*);
  line-height: --value(--text-* --line-height);
  margin: --value(--negative-*, [length]);
  tab-size: --value(--tab-size-*, integer, [integer]);
  padding: --modifier(integer, --leading-*, "normal");
  --weight: --value(--font-weight-*);
  width: a(1 * 2);
}
"#;

#[test]
fn a_wildcard_stays_part_of_its_name() {
    let project = tempfile::tempdir().unwrap();
    let mut template = "const a = css`\n".to_owned();
    for line in UTILITY.lines() {
        template.push_str("  ");
        template.push_str(line);
        template.push('\n');
    }
    template.push_str("`;\n");
    let files = [
        ("a.css", UTILITY.to_owned()),
        ("a.scss", UTILITY.to_owned()),
        ("a.less", UTILITY.to_owned()),
        ("a.ts", template),
    ];
    for (name, source) in &files {
        std::fs::write(project.path().join(name), source).unwrap();
    }
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "--no-cache"])
        .current_dir(project.path())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    for (name, source) in &files {
        assert_eq!(
            &std::fs::read_to_string(project.path().join(name)).unwrap(),
            source,
            "{name}"
        );
    }
}

#[test]
fn names_after_a_wildcard_and_products_are_spaced() {
    let project = tempfile::tempdir().unwrap();
    let source = "a {\n  width: --value(--c-*,--d-*);\n  height: --value(--c-*,[d]);\n  margin: b(d-*2);\n}\n";
    let expected = "a {\n  width: --value(--c-*, --d-*);\n  height: --value(--c-*, [d]);\n  margin: b(d- * 2);\n}\n";
    for run in 0..2 {
        for name in ["a.scss", "a.less"] {
            let path = project.path().join(name);
            if run == 0 {
                std::fs::write(&path, source).unwrap();
            }
            let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
                .args(["fmt", "--no-cache"])
                .current_dir(project.path())
                .output()
                .unwrap();
            assert!(output.status.success());
            assert_eq!(
                std::fs::read_to_string(path).unwrap(),
                expected,
                "{name} {run}"
            );
        }
    }
}
