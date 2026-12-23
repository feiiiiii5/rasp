use std::process::{Command, Output};

fn run(source: &str) -> (Output, String) {
    let project = tempfile::tempdir().unwrap();
    let path = project.path().join("a.proto");
    std::fs::write(&path, source).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "--no-cache", "a.proto"])
        .current_dir(project.path())
        .output()
        .unwrap();
    (output, std::fs::read_to_string(&path).unwrap())
}

const HEAD: &str = "syntax = \"proto3\";\n\npackage a;\n\n";

#[test]
fn a_file_stays_as_it_is_when_buf_would_drop_a_part_of_it() {
    for (rest, lost) in [
        ("message A {\n    string b = 1 [d];\n}\n", "d"),
        (
            "message A {\n    string b = 1 [(x) = {\n        foo: \"goo\" /* kept */,\n        bar: 1\n    }];\n}\n",
            "kept",
        ),
    ] {
        let source = format!("{HEAD}{rest}");
        let (output, after) = run(&source);
        let shown =
            String::from_utf8_lossy(&output.stdout) + String::from_utf8_lossy(&output.stderr);
        assert_eq!(after, source);
        assert_eq!(output.status.code(), Some(2), "{shown}");
        assert!(
            shown.contains(&format!("buf format would drop `{lost}`")),
            "{shown}"
        );
    }
}

#[test]
fn moved_and_joined_words_are_not_lost() {
    let source = format!(
        "{HEAD}import \"b.proto\"; // b\nimport \"a.proto\"; // a\nmessage A {{\n    ;\n    google . protobuf\n        .Any c = 2; /* d */\n}}\n"
    );
    let (output, after) = run(&source);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        after.contains("import \"a.proto\"; // a\nimport \"b.proto\"; // b\n"),
        "{after}"
    );
    assert!(
        after.contains("google.protobuf.Any c = 2; /* d */\n"),
        "{after}"
    );
}
