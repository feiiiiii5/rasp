use std::fmt::Write as _;
use std::process::Command;

fn formatted(config: (&str, &str), name: &str, source: &str) -> String {
    let project = tempfile::tempdir().unwrap();
    std::fs::write(project.path().join(config.0), config.1).unwrap();
    let path = project.path().join(name);
    std::fs::write(&path, source).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "--no-cache", name])
        .current_dir(project.path())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{config:?} {name}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    std::fs::read_to_string(&path).unwrap()
}

fn numbers(count: usize) -> String {
    (0..count).fold(String::new(), |mut list, n| {
        if n > 0 {
            list.push_str(", ");
        }
        write!(list, "a{n}").unwrap();
        list
    })
}

const OFF: (&str, &str) = (".editorconfig", "root = true\n[*]\nmax_line_length = off\n");

#[test]
fn no_limit_and_large_limits_leave_long_lines_alone() {
    let list = numbers(200);
    for config in [
        OFF,
        (".prettierrc", "{ \"printWidth\": 5000 }\n"),
        (".prettierrc", "{ \"printWidth\": 1000000 }\n"),
        ("rasp.toml", "[fmt]\nprint_width = 5000\n"),
    ] {
        for (name, source) in [
            ("a.js", format!("f({list});\n")),
            ("a.yaml", format!("a: [{list}]\n")),
            ("a.json", format!("[{}]\n", "\"a\", ".repeat(200) + "1")),
            ("a.css", format!("a {{\n  font-family: {list};\n}}\n")),
        ] {
            assert_eq!(
                formatted(config, name, &source),
                source,
                "{config:?} {name}"
            );
        }
    }
}

#[test]
fn a_limit_above_320_still_breaks_longer_lines() {
    let source = format!("f({});\n", numbers(200));
    let broken = formatted(
        (".prettierrc", "{ \"printWidth\": 400 }\n"),
        "a.js",
        &source,
    );
    assert_eq!(broken.lines().count(), 202);
    let short = format!("f({});\n", numbers(70));
    assert!(short.len() > 320 && short.len() < 400);
    assert_eq!(
        formatted((".prettierrc", "{ \"printWidth\": 400 }\n"), "a.js", &short),
        short
    );
}

#[test]
fn python_keeps_its_own_limit_when_the_editor_has_none() {
    let source = format!("f({})\n", numbers(60));
    assert!(
        formatted(OFF, "a.py", &source)
            .lines()
            .all(|line| line.len() <= 88)
    );
}

#[test]
fn an_editor_limit_of_zero_is_ignored() {
    let zero = (".editorconfig", "root = true\n[*]\nmax_line_length = 0\n");
    for (name, source) in [
        ("a.js", "f(1, 2);\n"),
        ("a.json", "{ \"a\": [1, 2] }\n"),
        ("a.yaml", "a: { b: 1 }\n"),
        ("a.css", "a {\n  font: a, b;\n}\n"),
        ("a.html", "<p>some text</p>\n"),
    ] {
        assert_eq!(formatted(zero, name, source), source, "{name}");
    }
    let long = format!("f({});\n", numbers(30));
    assert_eq!(formatted(zero, "a.js", &long).lines().count(), 32);
}
