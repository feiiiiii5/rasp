#![cfg(feature = "js")]

use std::io::Write as _;
use std::process::{Command, Stdio};

fn formatted(name: &str, input: &str) -> String {
    let dir = tempfile::tempdir().expect("temporary directory");
    let mut child = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "--stdin-filepath", name])
        .current_dir(dir.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("rasp starts");
    child
        .stdin
        .take()
        .expect("stdin is piped")
        .write_all(input.as_bytes())
        .expect("rasp reads its input");
    let output = child.wait_with_output().expect("rasp ends");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("the output is text")
}

fn assert_values(extension: &str, pairs: &[(&str, &str)]) {
    let sheet = |pick: fn(&(&str, &str)) -> String| {
        let lines: Vec<_> = pairs.iter().map(pick).collect();
        format!("a {{\n{}}}\n", lines.concat())
    };
    let name = format!("input.{extension}");
    let source = sheet(|(source, _)| format!("  b: {source};\n"));
    let expected = sheet(|(_, expected)| format!("  b: {expected};\n"));
    assert_eq!(formatted(&name, &source), expected);
    assert_eq!(formatted(&name, &expected), expected);
}

#[test]
fn a_number_glued_to_the_end_of_an_operation_is_not_split() {
    assert_values(
        "scss",
        &[
            ("$a + 2px-1.5px", "$a + 2px-1.5px"),
            ("$a+2px-1.5px", "$a + 2px-1.5px"),
            ("fn($a+2px-1.5px)", "fn($a + 2px-1.5px)"),
            ("#{$a * 1px-1.5px}", "#{$a * 1px-1.5px}"),
        ],
    );
    assert_values("less", &[("#fff-1.5em", "#fff-1.5em")]);
}

#[test]
fn a_call_after_a_glued_minus_keeps_its_parenthesis() {
    assert_values(
        "scss",
        &[
            ("fn($x:1--fn(2))", "fn($x: 1--fn(2))"),
            ("fn($x:1-fn(2))", "fn($x: 1-fn(2))"),
            ("calc(1-fn(2))", "calc(1-fn(2))"),
            ("1+$a--fn(2)", "1 + $a--fn(2)"),
            ("2*1px-fn(2)", "2 * 1px-fn(2)"),
            ("not 1-fn(2)", "not 1-fn(2)"),
        ],
    );
    for extension in ["css", "less"] {
        assert_values(extension, &[("calc(1-var(--x))", "calc(1-var(--x))")]);
    }
}

#[test]
fn a_sign_before_a_sign_or_beside_a_slash_keeps_its_space() {
    assert_values(
        "scss",
        &[
            ("1 + - -$a", "1 + - -$a"),
            ("(1 * - -1) * 2", "(1 * - -1) * 2"),
            ("1 / - 2", "1 / - 2"),
            ("- 1/2", "- 1/2"),
            ("- 50%/2", "- 50%/2"),
            ("- 1 /* c */ / 2", "- 1 /* c */ / 2"),
            ("1 / /* c */ - 2", "1 / /* c */ - 2"),
        ],
    );
}

#[test]
fn comments_and_addresses_beside_a_slash_do_not_hide_the_sign() {
    for sheet in [
        "$half: 1 / // see a/b\n  - 2;\n",
        "$half: 1 / // see http://x.y/z/\n  - 2;\n",
        "$half: 1 // c /\n  / - 2;\n",
        "$half: 1 // c */\n  / - 2;\n",
        "a { b: url(http://a.b/x.png); c: 1 / - 2; }",
        "a { b: \"http://a.b\" 1 / - 2; }",
        "$s: \"//cdn/x\"; $half: 1 / - 2;",
        "$s: \"é\"; $half: 1 /\r\n - 2;",
    ] {
        let once = formatted("input.scss", sheet);
        assert!(once.contains("- 2;"), "{once}");
        assert_eq!(formatted("input.scss", &once), once);
    }
}

#[test]
fn a_sign_that_decides_nothing_loses_its_space() {
    assert_values(
        "scss",
        &[
            ("- 2deg", "-2deg"),
            ("$a / - 2", "$a / -2"),
            ("($a / - 2)", "($a / -2)"),
            ("- 10px / $a", "-10px / $a"),
            ("- +1", "-+1"),
            ("+ -1", "+-1"),
        ],
    );
}

#[test]
fn a_glued_double_minus_in_less_stays_an_operation() {
    assert_values(
        "less",
        &[
            ("(@a)--1px", "(@a)--1px"),
            ("(@a)--@b", "(@a)--@b"),
            ("abs(1)--1px", "abs(1)--1px"),
            ("50%--(1%)", "50%--(1%)"),
            ("@m[@b]--1px", "@m[@b]--1px"),
            ("abs(1)--@b", "abs(1)--@b"),
            ("#fff--@a", "#fff--@a"),
            ("1px--@b", "1px--@b"),
        ],
    );
}

#[test]
fn a_double_minus_in_less_that_is_no_operation_is_set_apart() {
    assert_values(
        "less",
        &[
            ("1 --@b", "1 -- @b"),
            ("(@a) --@b", "(@a) -- @b"),
            ("\"a\"--@b", "\"a\" -- @b"),
            ("\"a\"--\"b\"", "\"a\" -- \"b\""),
            ("url(\"a.png\")--1px", "url(\"a.png\") --1px"),
        ],
    );
}

#[test]
fn a_dot_division_in_less_keeps_its_dot_everywhere() {
    assert_values(
        "less",
        &[
            ("2 * 1./ 4", "2 * 1./ 4"),
            ("1 ./ 2./ 4", "1 ./ 2./ 4"),
            ("2 + 1./ 4", "2 + 1./4"),
            ("min(3./2, 4)", "min(3./2, 4)"),
            ("round(100./3, 2)", "round(100./3, 2)"),
            ("min(1 + 3./2 * 2, 4)", "min(1 + 3./2 * 2, 4)"),
        ],
    );
    assert_values("css", &[("min(3./2, 4)", "min(3 / 2, 4)")]);
    let sheet = "@v: 4./ 2 + 1;
.x(@q:3./2) {
  a: b;
}
.g(@q) when (@q > 3./2) {
  .x(3./2);
  .x(1 + 3./@a);
}
";
    assert_eq!(formatted("input.less", sheet), sheet);
}
