#![cfg(all(unix, feature = "js"))]

use std::fs;
use std::process::Command;

fn formatted(name: &str, source: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join(name);
    fs::write(&file, source).unwrap();
    let mut printed = String::new();
    for _ in 0..2 {
        let run = Command::new(env!("CARGO_BIN_EXE_rasp"))
            .args(["fmt", "--no-cache", "."])
            .current_dir(dir.path())
            .env("RASP_NO_UPDATE_CHECK", "1")
            .output()
            .unwrap();
        assert!(run.status.success(), "{run:?}");
        let next = fs::read_to_string(&file).unwrap();
        assert!(printed.is_empty() || printed == next, "{printed}\n{next}");
        printed = next;
    }
    printed
}

const COMMENTS: &str = "// first\n";

fn json(source: &str, expected: &str) {
    assert_eq!(formatted("a.json", source), expected, "{source:?}");
    assert_eq!(
        formatted("a.json", &format!("{COMMENTS}{source}")),
        format!("{COMMENTS}{expected}"),
        "{source:?}"
    );
}

#[test]
fn a_blank_line_does_not_break_a_json_array_that_fits() {
    json("[\"a\",\n\n\"b\"]\n", "[\"a\", \"b\"]\n");
    json("[\n  true,\n\n  {},\n  []\n]\n", "[true, {}, []]\n");
    json(
        "{\"list\":[\"a\",\n\n\"b\"],\n\"c\":1}\n",
        "{ \"list\": [\"a\", \"b\"], \"c\": 1 }\n",
    );
}

#[test]
fn a_blank_line_stays_in_a_json_array_that_breaks() {
    let long = "x".repeat(50);
    json(
        &format!("[\"{long}\",\n\n\n\"{long}\",\"b\"]\n"),
        &format!("[\n  \"{long}\",\n\n  \"{long}\",\n  \"b\"\n]\n"),
    );
    json(
        "[{\"a\":1,\"b\":2},\n\n{\"a\":1,\"b\":2}]\n",
        "[\n  { \"a\": 1, \"b\": 2 },\n\n  { \"a\": 1, \"b\": 2 }\n]\n",
    );
    json("[1,\n\n2]\n", "[\n  1,\n\n  2\n]\n");
}

#[test]
fn a_blank_line_breaks_a_json_object_on_either_side_of_the_comma() {
    let expected = "{\n  \"a\": 1,\n\n  \"b\": 2\n}\n";
    json("{\"a\":1,\n\n\"b\":2}\n", expected);
    json("{\"a\":1\n\n,\"b\":2}\n", expected);
    json("{\"a\":1\n\n\n,\n\"b\":2}\n", expected);
    json("{\"a\":1\n,\n\n\"b\":2}\n", "{ \"a\": 1, \"b\": 2 }\n");
}

#[test]
fn a_blank_line_does_not_break_a_javascript_array_that_fits() {
    let long = "x".repeat(50);
    let source = format!(
        "const a = [\n  \"a\",\n\n  \"b\",\n];\nconst [b,\n\nc] = a;\ntype T = [A,\n\nB];\nconst d = [\"{long}\",\n\n\"{long}\"];\nconst e = [1,\n\n2];\n"
    );
    assert_eq!(
        formatted("a.ts", &source),
        format!(
            "const a = [\"a\", \"b\"];\nconst [b, c] = a;\ntype T = [A, B];\nconst d = [\n  \"{long}\",\n\n  \"{long}\",\n];\nconst e = [\n  1,\n\n  2,\n];\n"
        )
    );
}
