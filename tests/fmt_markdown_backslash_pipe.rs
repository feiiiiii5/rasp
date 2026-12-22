use std::process::Command;

fn formatted(text: &str) -> String {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("a.md");
    std::fs::write(&path, text).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "--no-cache"])
        .current_dir(root.path())
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    std::fs::read_to_string(&path).unwrap()
}

#[test]
fn a_pipe_after_two_backslashes_stays_where_it_is() {
    for (row, expected) in [
        (r"| a\\|b | c |", "| a\\\\|b | c   |"),
        (r"| `*a_b\\|\\|_c*` | c|", "| `*a_b\\\\|\\\\|_c*` | c   |"),
        (r"|a\\\\|b|c|", "| a\\\\\\\\|b | c   |"),
        (r"| a | b\\|", "| a   | b\\\\| |"),
        (r"| a | b\\| |", "| a   | b\\\\| |"),
    ] {
        let text = format!("| x | y |\n| - | - |\n{row}\n");
        let after = formatted(&text);
        assert_eq!(after.lines().last(), Some(expected), "{after}");
        assert_eq!(formatted(&after), after);
    }
}

#[test]
fn a_header_keeps_its_pipe_after_two_backslashes() {
    let text = "| x\\\\|y |\n| --- | --- |\n| a | b |\n";
    let after = formatted(text);
    assert_eq!(after, "| x\\\\|y |\n| ----- | --- |\n| a     | b   |\n");
    assert_eq!(formatted(&after), after);
}

#[test]
fn other_backslashes_in_a_table_change_nothing() {
    for row in ["| a\\|b | c |", "| a\\\\ | c |", "| `a\\|b\\` | c |"] {
        let text = format!("| x | y |\n| - | - |\n{row}\n");
        let after = formatted(&text);
        let last = after.lines().last().unwrap().replace("   ", " ");
        assert_eq!(last, row, "{after}");
    }
}
