#![cfg(feature = "sql")]

use std::fmt::Write as _;
use std::path::Path;
use std::process::{Command, Output};

const WHOLE: &str = "-- sqruff:max_line_length:80\n";
const LISTS: &str = "[sqruff]\ndialect = mysql\n";

fn project(files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".git")).unwrap();
    for (rel, text) in files {
        let path = dir.path().join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    dir
}

fn command(root: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_rasp"));
    _ = command
        .args(args)
        .current_dir(root)
        .env("NO_COLOR", "1")
        .env("RASP_CACHE_DIR", root.join(".cache"))
        .env_remove("GITHUB_ACTIONS");
    command
}

fn rasp(root: &Path, args: &[&str]) -> Output {
    command(root, args).output().unwrap()
}

fn shown(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
    .replace('\\', "/")
}

fn read(root: &Path, rel: &str) -> String {
    std::fs::read_to_string(root.join(rel)).unwrap()
}

fn config(dialect: &str) -> String {
    format!("[sqruff]\ndialect = {dialect}\n")
}

fn same_as_whole(dialect: &str, text: &str) -> String {
    same_with(&config(dialect), text)
}

fn same_with(config: &str, text: &str) -> String {
    let start = if text.contains('\r') {
        WHOLE.replace('\n', "\r\n")
    } else {
        WHOLE.to_owned()
    };
    let whole = format!("{start}{text}");
    let dir = project(&[
        (".sqruff", config),
        ("pieces.sql", text),
        ("whole.sql", &whole),
    ]);
    let output = rasp(dir.path(), &["fmt", "."]);
    assert!(output.status.success(), "{}", shown(&output));
    let made = read(dir.path(), "pieces.sql");
    let whole = read(dir.path(), "whole.sql");
    assert_eq!(whole.strip_prefix(&start), Some(made.as_str()), "{config}");
    let output = rasp(dir.path(), &["fmt", "--check", "."]);
    assert!(output.status.success(), "{}", shown(&output));
    made
}

struct Numbers(u64);

impl Numbers {
    fn below(&mut self, end: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 % u64::try_from(end).unwrap()).unwrap()
    }

    fn pick<'a>(&mut self, from: &[&'a str]) -> &'a str {
        from[self.below(from.len())]
    }

    fn value(&mut self) -> String {
        match self.below(5) {
            0 => "NULL".to_owned(),
            1 => self.below(1_000_000).to_string(),
            2 => format!("{}.{:02}", self.below(9000), self.below(100)),
            _ => {
                let count = self.below(9);
                let words: Vec<_> = (0..count)
                    .map(|_| self.pick(&["lorem", "ipsum", "it''s", "日本", "é", "a;", "(b"]))
                    .collect();
                format!("'{}'", words.join(" "))
            }
        }
    }

    fn row(&mut self, width: usize) -> String {
        let values: Vec<_> = (0..width).map(|_| self.value()).collect();
        format!("({})", values.join(self.pick(&[",", ", "])))
    }
}

#[test]
fn single_inserts_become_what_the_whole_file_becomes() {
    let mut numbers = Numbers(7);
    for dialect in ["ansi", "mysql", "postgres", "sqlite", "snowflake"] {
        let mut text = String::new();
        for index in 0..40 {
            let row = numbers.row(1 + index % 6);
            _ = writeln!(text, "INSERT INTO t{} VALUES {row};", index % 3);
        }
        drop(same_as_whole(dialect, &text));
    }
}

#[test]
fn inserts_of_many_rows_become_what_the_whole_file_becomes() {
    let mut numbers = Numbers(11);
    for separator in [",", ", ", ",\n", ",\n\t", "\n, "] {
        for (width, end) in [(3, " ;\n"), (7, "; \n")] {
            let rows: Vec<_> = (0..30).map(|_| numbers.row(width)).collect();
            let rows = rows.join(separator);
            let text = format!("INSERT INTO t VALUES {rows}{end}SELECT  1;\n");
            drop(same_as_whole("mysql", &text));
        }
    }
}

#[test]
fn queries_become_what_the_whole_file_becomes() {
    let text = "\
-- first
SELECT  a,b FROM t WHERE a>1;

select c   FROM u;


CREATE TABLE  x (a int,  b varchar(20));
/* a ; in a comment */ SELECT 'a ;
 b' ,c FROM t;
SELECT a, b, c, d, e, f, g, h, i, j, k, l, m, n, o, p, q, r FROM some_table WHERE a = 1 AND b = 2;
WITH x AS (SELECT  1), y AS (SELECT 2) SELECT * FROM x; SELECT  2;
Select Null, true, FALSE;
";
    let made = same_as_whole("postgres", text);
    assert!(made.contains("SELECT c FROM u;"), "{made}");
    let no_end = text.trim_end();
    drop(same_as_whole("postgres", &format!("{no_end}\n\n")));
    drop(same_as_whole("postgres", no_end));
}

#[test]
fn a_statement_follows_the_case_of_the_keywords_before_it() {
    for (first, second, expected) in [
        ("select a from t", "SELECT b FROM t", "select b from t"),
        ("SELECT a FROM t", "select b from t", "SELECT b FROM t"),
    ] {
        let text = format!("{first};\n{second};\n");
        let made = same_as_whole("ansi", &text);
        assert_eq!(made, format!("{first};\n{expected};\n"));
    }
}

#[test]
fn text_with_a_semicolon_at_the_end_of_a_line_is_not_cut() {
    let body = "\
CREATE FUNCTION f() RETURNS int AS $$
BEGIN
    PERFORM  1;
    RETURN  2;
END;
$$ LANGUAGE plpgsql;
SELECT  'a;
b;
', 1;
";
    let made = same_as_whole("postgres", body);
    assert!(made.contains("    PERFORM  1;\n    RETURN  2;\n"), "{made}");
    assert!(made.contains("SELECT 'a;\nb;\n', 1;"), "{made}");
}

#[test]
fn windows_line_endings_and_a_byte_order_mark_stay() {
    let unix = "SELECT  1;\nSELECT  'é' ;\n\nSELECT  1;\nSELECT  'è' ;\n";
    let text = format!("\u{feff}{}", unix.replace('\n', "\r\n"));
    let dir = project(&[("a.sql", &text)]);
    let output = rasp(dir.path(), &["fmt", "."]);
    assert!(output.status.success(), "{}", shown(&output));
    let expected = "SELECT 1;\nSELECT 'é';\n\nSELECT 1;\nSELECT 'è';\n";
    let expected = format!("\u{feff}{}", expected.replace('\n', "\r\n"));
    assert_eq!(read(dir.path(), "a.sql"), expected);
}

#[test]
fn a_large_dump_is_formatted() {
    let mut text = String::new();
    let mut expected = String::new();
    let mut index = 0;
    while text.len() < 300_000 {
        _ = writeln!(text, "INSERT INTO t VALUES ({index},'row {index}');");
        _ = writeln!(expected, "INSERT INTO t VALUES ({index}, 'row {index}');");
        index += 1;
    }
    let dir = project(&[("dump.sql", &text)]);
    let output = rasp(dir.path(), &["fmt", "."]);
    assert!(output.status.success(), "{}", shown(&output));
    assert_eq!(read(dir.path(), "dump.sql"), expected);
    let output = rasp(dir.path(), &["fmt", "--check", "."]);
    assert!(output.status.success(), "{}", shown(&output));
}

#[test]
fn a_large_file_names_the_statement_that_cannot_be_parsed() {
    let mut text = "INSERT INTO t VALUES (1,'a');\n".repeat(40_000);
    text.push_str("SELECT 1;\nTHIS IS  NOT (SQL;\n");
    let dir = project(&[("dump.sql", &text)]);
    let output = rasp(dir.path(), &["fmt", "."]);
    let shown = shown(&output);
    let message = "dump.sql could not be parsed as ansi SQL at line 40002";
    assert!(shown.contains(message), "{shown}");
    assert_eq!(read(dir.path(), "dump.sql"), text);
}

#[test]
fn a_statement_does_not_indent_the_ones_after_it() {
    let text = "SELECT  a FROM t UNPIVOT (a FOR b IN (c));\n\nSELECT 1;\n";
    let dir = project(&[(".sqruff", &config("sparksql")), ("a.sql", text)]);
    let output = rasp(dir.path(), &["fmt", "."]);
    assert!(output.status.success(), "{}", shown(&output));
    let made = read(dir.path(), "a.sql");
    assert!(made.ends_with(";\n\nSELECT 1;\n"), "{made}");
}

fn rows(count: usize, row: impl Fn(usize) -> String, separator: &str) -> String {
    let rows: Vec<_> = (0..count).map(row).collect();
    format!("INSERT INTO t VALUES {};\n", rows.join(separator))
}

#[test]
fn rows_with_windows_line_endings_keep_them() {
    let wide = |_| format!("('{0}', '{0}')", "y".repeat(50));
    for separator in [",\n", ", ", ",", "\n, "] {
        for end in ["", "SELECT  1;\n"] {
            let text = format!("{}{end}", rows(30, wide, separator));
            let made = same_with(LISTS, &text.replace('\n', "\r\n"));
            assert_eq!(made.matches('\n').count(), made.matches("\r\n").count());
        }
    }
}

#[test]
fn a_large_insert_at_the_end_of_a_windows_file_is_formatted() {
    let text = rows(9000, |row| format!("({row},'a')"), ",\n").replace('\n', "\r\n");
    let dir = project(&[(".sqruff", LISTS), ("a.sql", &text)]);
    let output = rasp(dir.path(), &["fmt", "."]);
    assert!(output.status.success(), "{}", shown(&output));
    assert!(read(dir.path(), "a.sql").contains("(8999, 'a');\r\n"));
}

#[test]
fn rows_with_mixed_case_literals_follow_the_first_one() {
    let mixed = |row| match row {
        0..60 => "(1, 'some text of a row')".to_owned(),
        row if row % 2 == 0 => "(null, TRUE)".to_owned(),
        _ => "(NULL, true)".to_owned(),
    };
    for separator in [",\n", ","] {
        let made = same_with(LISTS, &rows(100, mixed, separator));
        assert!(!made.contains("NULL") && !made.contains("TRUE"), "{made}");
    }
}

#[test]
fn a_long_first_row_does_not_move_the_commas_of_the_others() {
    let config = format!("{LISTS}[sqruff:layout:type:comma]\nline_position = leading\n");
    let long = |row| match row {
        0 => format!("('{0}', '{0}')", "y".repeat(50)),
        _ => "(1, 'some text of a row')".to_owned(),
    };
    let text = rows(100, long, ",\n");
    drop(same_with(&config, &text));
    drop(same_with(LISTS, &text));
}

#[test]
fn a_file_does_not_change_the_layout_of_another() {
    let files = [
        ("a.sql", "INSERT INTO t VALUES (null, TRUE, 1);\n"),
        ("b.sql", "INSERT INTO t VALUES (1, TRUE, null);\n"),
        ("c.sql", "SELECT a::NUMERIC(10,  2) FROM t;\n"),
        ("d.sql", "SELECT a::NUMERIC('x',  2) FROM t;\n"),
        ("e.sql", "SELECT  1 FROM t TABLESAMPLE BERNOULLI (1);\n"),
        ("f.sql", "SELECT  1 FROM t TABLESAMPLE BERNOULLI ('x');\n"),
    ];
    for dialect in ["postgres", "clickhouse"] {
        let settings = config(dialect);
        let mut alone = Vec::new();
        for (name, text) in files {
            let dir = project(&[(".sqruff", &settings), (name, text)]);
            drop(rasp(dir.path(), &["fmt", "."]));
            alone.push(read(dir.path(), name));
        }
        let dir = project(&files);
        std::fs::write(dir.path().join(".sqruff"), &settings).unwrap();
        for order in [[0, 1, 2, 3, 4, 5], [5, 4, 3, 2, 1, 0]] {
            for index in order {
                let (name, text) = files[index];
                std::fs::write(dir.path().join(name), text).unwrap();
            }
            drop(rasp(dir.path(), &["fmt", "--no-cache", "."]));
            let together: Vec<_> = files
                .iter()
                .map(|(name, _)| read(dir.path(), name))
                .collect();
            assert_eq!(together, alone, "{dialect}");
        }
    }
}

#[test]
fn settings_that_reach_beyond_a_statement_are_followed() {
    let lines = "SELECT 1;\n\nSELECT 2;\nSELECT 3;\n";
    for (key, expected) in [
        (
            "maximum_empty_lines_between_statements = 0",
            "SELECT 1;\nSELECT 2;\nSELECT 3;\n",
        ),
        (
            "minimum_empty_lines_between_statements = 1",
            "SELECT 1;\n\nSELECT 2;\n\nSELECT 3;\n",
        ),
    ] {
        let config = format!("[sqruff]\nrules = layout\n[sqruff:rules:layout.newlines]\n{key}\n");
        assert_eq!(same_with(&config, lines), expected);
    }
    let config = "[sqruff]\nrules = layout\n[sqruff:layout:type:alias_expression]\nspacing_before = align\nalign_within = select_clause\nalign_scope = bracketed\n";
    let text = ["1", "1000000", "1", "22222222222"]
        .map(|number| format!("SELECT\n    {number} AS a,\n    b AS c\nFROM t;\n"))
        .concat();
    let made = same_with(config, &text);
    assert!(made.contains("    b       AS c\n"), "{made}");
}

#[test]
fn a_file_of_medium_size_names_the_statement_that_cannot_be_parsed() {
    let mut text = "INSERT INTO t VALUES (1, 'some text of a row');\n".repeat(8000);
    text.push_str("THIS IS  NOT (SQL;\n");
    let dir = project(&[("dump.sql", &text)]);
    let output = rasp(dir.path(), &["fmt", "."]);
    let shown = shown(&output);
    let message = "dump.sql could not be parsed as ansi SQL at line 8001";
    assert!(shown.contains(message), "{shown}");
}

#[test]
fn a_comment_after_a_large_insert_stays_with_it() {
    let text = rows(9000, |row| format!("({row},'a')"), ",\n");
    let text = format!("{} -- end\nSELECT  1;\n", text.trim_end());
    let dir = project(&[(".sqruff", LISTS), ("a.sql", &text)]);
    let output = rasp(dir.path(), &["fmt", "."]);
    assert!(output.status.success(), "{}", shown(&output));
    let made = read(dir.path(), "a.sql");
    assert!(made.ends_with("(8999, 'a'); -- end\nSELECT 1;\n"), "{made}");
}

#[test]
fn a_fix_that_the_grammar_cannot_read_back_is_left_out() {
    let text = "SET execution.runtime-mode = streaming;\nSELECT  1;\n";
    let dir = project(&[(".sqruff", &config("flink")), ("a.sql", text)]);
    let output = rasp(dir.path(), &["fmt", "."]);
    assert!(output.status.success(), "{}", shown(&output));
    assert_eq!(read(dir.path(), "a.sql"), text.replace("  ", " "));
    let output = rasp(dir.path(), &["fmt", "--check", "."]);
    assert!(output.status.success(), "{}", shown(&output));
}

#[test]
fn a_rule_that_sqruff_forgot_does_not_end_the_run() {
    let text = "ALTER DATABASE d WITH ALLOW_CONNECTIONS  true;";
    let raw = config("redshift");
    let placeholder = format!(
        "{raw}templater = placeholder\n[sqruff:templater:placeholder]\nparam_style = colon\n"
    );
    for (settings, text) in [
        (&raw, format!("{text}\n")),
        (&raw, format!("{text} -- noqa: LT05\n")),
        (&raw, format!("{text}\r\nSELECT 1;\n")),
        (&placeholder, format!("{text}\n")),
    ] {
        for args in [&["lint", "."][..], &["fmt", "."], &["lint", "--fix", "."]] {
            let dir = project(&[
                (".sqruff", settings),
                ("a.sql", &text),
                ("b.sql", "SELECT  1;\n"),
            ]);
            let output = rasp(dir.path(), args);
            assert!(
                output.status.code().is_some_and(|code| code < 2),
                "{output:?}"
            );
            assert!(!shown(&output).contains("panicked"), "{}", shown(&output));
            if args.len() == 3 || args == ["fmt", "."] {
                assert_eq!(read(dir.path(), "b.sql"), "SELECT 1;\n");
            }
        }
    }
}

#[test]
fn a_comment_with_noqa_keeps_its_line() {
    let text =
        "SELECT  1; -- noqa\nSELECT  2;\nSELECT  3; -- noqa: LT01\nSELECT  4; -- noqa: LT05\n";
    let fixed =
        "SELECT  1; -- noqa\nSELECT 2;\nSELECT  3; -- noqa: LT01\nSELECT 4; -- noqa: LT05\n";
    for args in [&["fmt", "."][..], &["lint", "--fix", "."]] {
        for ending in ["\n", "\r\n"] {
            let dir = project(&[("a.sql", &text.replace('\n', ending))]);
            drop(rasp(dir.path(), args));
            assert_eq!(read(dir.path(), "a.sql"), fixed.replace('\n', ending));
        }
    }
}

#[test]
fn blanks_at_the_end_of_a_line_do_not_count_for_the_shape() {
    let config = "[sqruff]\nmax_line_length = 60\nrules = LT05\n";
    let statement = |letters: usize| {
        let text = "x".repeat(letters);
        format!("DELETE FROM t WHERE abcdef = 1 AND cdefgh = '{text}'   \n    AND d = 1;\n")
    };
    let start = WHOLE.replace("80", "60");
    for lengths in [[14, 15], [15, 14]] {
        let text: String = lengths.map(statement).concat();
        let dir = project(&[
            (".sqruff", config),
            ("pieces.sql", &text),
            ("whole.sql", &format!("{start}{text}")),
        ]);
        let output = command(dir.path(), &["fmt", "."])
            .env("RAYON_NUM_THREADS", "1")
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", shown(&output));
        let whole = read(dir.path(), "whole.sql");
        let made = read(dir.path(), "pieces.sql");
        assert_eq!(whole.strip_prefix(&start), Some(made.as_str()));
    }
}

#[test]
fn a_comment_after_rows_on_one_line_becomes_what_the_whole_file_becomes() {
    let text = rows(200, |row| format!("({row}, 'row {row}')"), ", ");
    drop(same_with(LISTS, &format!("{} -- end\n", text.trim_end())));
}

#[test]
fn a_text_that_the_grammar_knows_is_not_taken_for_another() {
    let good = "alter warehouse w set scaling_policy = 'ECONOMY';\n";
    let bad = "alter warehouse w set scaling_policy = 'ECONMY';\n";
    let both = [good, bad].concat();
    let settings = config("snowflake");
    let dir = project(&[
        (".sqruff", &settings),
        ("a.sql", good),
        ("b.sql", bad),
        ("c.sql", &both),
    ]);
    for (target, warnings) in [("a.sql", 0), ("b.sql", 1), ("c.sql", 1), (".", 2)] {
        for threads in ["1", "4"] {
            let output = command(dir.path(), &["fmt", "--no-cache", "--check", target])
                .env("RAYON_NUM_THREADS", threads)
                .output()
                .unwrap();
            let shown = shown(&output);
            let found = shown
                .matches("could not be parsed as snowflake SQL")
                .count();
            assert_eq!(found, warnings, "{target} {threads}: {shown}");
        }
    }
}

#[test]
fn a_text_that_sqruff_reads_in_another_way_is_not_taken_for_another() {
    for (dialect, text) in [
        ("sqlite", "SELECT  1 FROM t WHERE a = 'a\\' AND b = 1;\n"),
        ("bigquery", "SELECT  1 FROM t WHERE a = 'x''y';\n"),
    ] {
        let settings = config(dialect);
        let plain = text.replace('\\', "").replace("x''y", "xy");
        let alone = project(&[(".sqruff", &settings), ("b.sql", text)]);
        let together = project(&[(".sqruff", &settings), ("a.sql", &plain), ("b.sql", text)]);
        let mut made = Vec::new();
        for dir in [&alone, &together] {
            let output = command(dir.path(), &["fmt", "--no-cache", "."])
                .env("RAYON_NUM_THREADS", "1")
                .output()
                .unwrap();
            let warned = shown(&output).contains("b.sql");
            made.push((read(dir.path(), "b.sql"), warned));
        }
        assert_eq!(made.first(), made.last(), "{dialect}");
    }
}

#[test]
fn the_last_statement_without_a_line_end_follows_the_file() {
    let long = "SELECT customer_identifier, customer_name, customer_address, customer_name, customer_address FROM customers";
    let text = format!("SELECT  1;\r\n{long}");
    let made = same_with(LISTS, &text);
    assert!(
        made.ends_with("\r\n") && made.matches('\n').count() > 5,
        "{made}"
    );
    assert_eq!(made.matches('\n').count(), made.matches("\r\n").count());
}

#[test]
fn rows_with_two_comma_styles_become_what_the_whole_file_becomes() {
    let config = "[sqruff]\ndialect = mysql\nmax_line_length = 50\n";
    let row = "(NULL, 8149, 314, NULL, NULL, '#', 1 + 2, 9555389)";
    let mut text = format!("INSERT INTO t VALUES\n{row}\n, {row}");
    for index in 0..60 {
        text.push_str(if index % 2 == 0 { ",\n" } else { "\n, " });
        text.push_str(row);
    }
    text.push_str(";\n");
    let start = WHOLE.replace("80", "50");
    let dir = project(&[
        (".sqruff", config),
        ("pieces.sql", &text),
        ("whole.sql", &format!("{start}{text}")),
    ]);
    let output = rasp(dir.path(), &["fmt", "."]);
    assert!(output.status.success(), "{}", shown(&output));
    let whole = read(dir.path(), "whole.sql");
    let made = read(dir.path(), "pieces.sql");
    assert_eq!(whole.strip_prefix(&start), Some(made.as_str()));
}

#[test]
fn a_blank_start_before_a_long_line_with_a_comment_does_not_end_the_run() {
    let text = "\nSELECT 'a long text here that goes on', 'and another text of some length' -- the comment\nFROM customers\n";
    let dir = project(&[("a.sql", text)]);
    for args in [
        &["lint", "."][..],
        &["fmt", "--check", "."],
        &["fmt", "."],
        &["fmt", "--check", "."],
    ] {
        let output = rasp(dir.path(), args);
        assert!(
            output.status.code().is_some_and(|code| code < 2),
            "{output:?}"
        );
    }
    let made = read(dir.path(), "a.sql");
    assert!(made.contains("-- the comment\n"), "{made}");
}

#[test]
fn a_minus_before_the_end_of_a_statement_is_judged_with_the_rest() {
    let text = "SELECT  1 --;\n\nSELECT  2;\n";
    let dir = project(&[(".sqruff", &config("mariadb")), ("a.sql", text)]);
    let output = rasp(dir.path(), &["fmt", "."]);
    assert!(
        shown(&output).contains("could not be parsed"),
        "{}",
        shown(&output)
    );
    assert_eq!(read(dir.path(), "a.sql"), text);
}

#[test]
fn a_file_with_every_kind_of_line_end_keeps_them() {
    let text = "SELECT  1;\r\nSELECT 2;\r SELECT 3;\r\nSELECT 4;\nSELECT 5;\r\n";
    let dir = project(&[("a.sql", text)]);
    drop(rasp(dir.path(), &["fmt", "."]));
    let made = read(dir.path(), "a.sql");
    assert!(made.ends_with("SELECT 4;\nSELECT 5;\r\n"), "{made:?}");
}
