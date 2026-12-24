#![cfg(feature = "sql")]

use std::path::Path;
use std::process::{Command, Output, Stdio};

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
    let output = command(root, args).output().unwrap();
    let code = output.status.code();
    assert!(code.is_some_and(|code| code != 101), "{args:?}: {output:?}");
    output
}

fn with_stdin(root: &Path, args: &[&str], text: &str) -> Output {
    let mut child = command(root, args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    std::io::Write::write_all(&mut child.stdin.take().unwrap(), text.as_bytes()).unwrap();
    child.wait_with_output().unwrap()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).replace('\\', "/")
}

fn shown(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        stderr(output)
    )
}

fn read(root: &Path, rel: &str) -> String {
    std::fs::read_to_string(root.join(rel)).unwrap()
}

fn config(dialect: &str, rules: &str) -> String {
    let rules = if rules.is_empty() {
        String::new()
    } else {
        format!("rules = {rules}\n")
    };
    format!("[sqruff]\ndialect = {dialect}\n{rules}")
}

fn squeezed(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn formatted(dialect: &str, rules: &str, text: &str) -> Vec<String> {
    [&["fmt", "."][..], &["lint", "--fix", "."]]
        .into_iter()
        .map(|args| {
            let dir = project(&[(".sqruff", &config(dialect, rules)), ("a b/q.sql", text)]);
            let output = rasp(dir.path(), args);
            if args == ["fmt", "."] {
                assert!(output.status.success(), "{text}: {}", stderr(&output));
                let again = rasp(dir.path(), &["fmt", "--check", "."]);
                assert!(again.status.success(), "{text} is not stable");
            }
            read(dir.path(), "a b/q.sql")
        })
        .collect()
}

#[test]
fn a_column_after_a_comment_stays_a_column() {
    for (dialect, text) in [
        ("ansi", "SELECT -- c1\n    a\nFROM t;\n"),
        ("ansi", "SELECT DISTINCT -- c1\n    a\nFROM t;\n"),
        ("tsql", "SELECT TOP 5 -- c1\n    a\nFROM t;\n"),
        ("mysql", "SELECT # c1\n    a\nFROM t;\n"),
        ("ansi", "SELECT /* c1 */ -- c2\n    a\nFROM t;\n"),
    ] {
        for rules in ["all", "layout"] {
            for result in formatted(dialect, rules, text) {
                let kept = result.lines().any(|line| line.trim() == "a");
                assert!(kept, "{dialect} {rules}: {result}");
            }
        }
    }
}

#[test]
fn the_value_of_a_setting_is_kept() {
    for (dialect, text) in [
        ("hive", "SET mapreduce.job.queuename=etl-high;\n"),
        ("impala", "SET REQUEST_POOL=etl-high;\n"),
        ("sparksql", "SET spark.app.name=etl-high;\n"),
    ] {
        for result in formatted(dialect, "", text) {
            assert!(result.contains("etl-high"), "{dialect}: {result}");
        }
    }
}

#[test]
fn operator_names_of_postgres_are_kept() {
    let create = "CREATE OPERATOR <~> (LEFTARG = box, RIGHTARG = box, FUNCTION = f);\n";
    for (text, name) in [
        ("SELECT a OPERATOR(public.<%) b FROM t;\n", "<%"),
        ("SELECT a OPERATOR(pg_catalog.@>) b FROM t;\n", "@>"),
        (create, "<~>"),
    ] {
        for result in formatted("postgres", "", text) {
            assert!(result.contains(name), "{result}");
        }
    }
}

#[test]
fn a_file_that_cannot_be_parsed_is_named() {
    let broken = "SELECT  a   FROM {{ ref('x') }};\n";
    let dir = project(&[
        ("broken.sql", broken),
        ("good.sql", "SELECT  a   FROM t;\n"),
    ]);
    for _ in 0..2 {
        let output = rasp(dir.path(), &["fmt", "."]);
        assert!(output.status.success(), "{}", stderr(&output));
        let message =
            "broken.sql could not be parsed as ansi SQL at line 1, so it was left unformatted";
        assert!(stderr(&output).contains(message), "{}", stderr(&output));
        assert!(!stderr(&output).contains("good.sql"));
    }
    assert_eq!(read(dir.path(), "broken.sql"), broken);
    assert_eq!(read(dir.path(), "good.sql"), "SELECT a FROM t;\n");
    let output = rasp(dir.path(), &["lint", "--fix", "."]);
    assert!(stderr(&output).contains("skipped broken.sql: it could not be parsed as ansi SQL"));
    let output = with_stdin(dir.path(), &["fmt", "--stdin-filepath", "x.sql"], broken);
    assert_eq!(String::from_utf8_lossy(&output.stdout), broken);
    assert!(stderr(&output).contains("x.sql could not be parsed"));
}

#[test]
fn lint_names_a_file_that_it_could_not_read_in_full() {
    let dir = project(&[("a.sql", "SELECT a FROM t\nSELECT b FROM u\n")]);
    let output = rasp(dir.path(), &["lint", "."]);
    let message = "a.sql: it could not be parsed as ansi SQL at line 2";
    assert!(stderr(&output).contains(message), "{output:?}");
    let output = rasp(dir.path(), &["lint", "--output-format", "json", "."]);
    let json = String::from_utf8_lossy(&output.stdout);
    assert!(json.contains("\"complete\": false"), "{json}");
}

#[test]
fn an_unknown_dialect_is_an_error_and_no_crash() {
    let dir = project(&[
        (".sqruff", "[sqruff]\ndialect = postgresql\n"),
        ("a.sql", "SELECT  a   FROM t;\n"),
    ]);
    let output = rasp(dir.path(), &["fmt", "."]);
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    let shown = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        stderr(&output)
    );
    assert!(shown.contains("unknown dialect \"postgresql\""), "{shown}");
}

#[test]
fn a_byte_order_mark_is_kept_and_the_file_is_formatted() {
    for result in formatted("ansi", "", "\u{feff}SELECT  a   FROM t;\n") {
        assert_eq!(result, "\u{feff}SELECT a FROM t;\n");
    }
    let dir = project(&[("a.sql", "\u{feff}SELECT a FROM t;\n")]);
    let output = rasp(dir.path(), &["lint", "."]);
    assert!(output.status.success(), "{output:?}");
}

#[test]
fn a_fix_in_a_file_with_windows_line_endings_changes_nothing_else() {
    for result in formatted(
        "ansi",
        "",
        "SELECT  'a\r\nb'   FROM t;\r\nSELECT b\r\nFROM t;\r\n",
    ) {
        assert_eq!(result, "SELECT 'a\r\nb' FROM t;\r\nSELECT b\r\nFROM t;\r\n");
    }
    for result in formatted("ansi", "", "SELECT a,b FROM t\r\n") {
        assert!(!result.replace("\r\n", "").contains('\n'), "{result:?}");
        assert_eq!(squeezed(&result), "SELECT a, b FROM t");
    }
}

#[test]
fn a_sqlfluffignore_that_cannot_be_read_stops_the_run() {
    let messy = "SELECT  a   FROM t;\n";
    let dir = project(&[
        ("db/.sqlfluffignore", "old/\n[z-a]\n"),
        ("db/old/a.sql", messy),
    ]);
    for args in [&["fmt", "."][..], &["lint", "--fix", "."]] {
        let output = rasp(dir.path(), args);
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        assert!(
            stderr(&output).contains("db/.sqlfluffignore"),
            "{}",
            stderr(&output)
        );
        assert_eq!(read(dir.path(), "db/old/a.sql"), messy);
    }
}

#[test]
fn the_size_limit_on_stdin_is_that_of_the_text() {
    let large = format!("SELECT  a   FROM t;\n{}", "-- row\n".repeat(3000));
    let small = "SELECT  a   FROM t;\n";
    let dir = project(&[
        (".sqruff", "[sqruff]\nlarge_file_skip_byte_limit = 1000\n"),
        ("large.sql", &large),
        ("small.sql", small),
    ]);
    let output = with_stdin(dir.path(), &["fmt", "--stdin-filepath", "large.sql"], small);
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "SELECT a FROM t;\n"
    );
    for name in ["small.sql", "new.sql"] {
        let output = with_stdin(dir.path(), &["fmt", "--stdin-filepath", name], &large);
        assert_eq!(String::from_utf8_lossy(&output.stdout), large);
        assert!(
            stderr(&output).contains("21020 bytes is over"),
            "{}",
            stderr(&output)
        );
    }
}

#[test]
fn a_size_limit_that_is_no_number_is_an_error_of_its_folder() {
    let messy = "SELECT  a   FROM t;\n";
    let dir = project(&[
        (
            "bad/.sqruff",
            "[sqruff]\nlarge_file_skip_byte_limit = many\n",
        ),
        ("bad/a.sql", messy),
        ("good/a.sql", messy),
    ]);
    for args in [
        &["fmt", "."][..],
        &["lint", "."],
        &["lint", "--fix", "bad/a.sql"],
    ] {
        let output = rasp(dir.path(), args);
        let message = "large_file_skip_byte_limit cannot be converted to an integer";
        let shown = shown(&output);
        assert!(shown.contains(message), "{shown}");
        assert!(shown.contains("bad/a.sql"), "{shown}");
        let walked = args == ["lint", "."];
        assert_eq!(output.status.code() == Some(2), !walked, "{output:?}");
    }
    assert_eq!(read(dir.path(), "bad/a.sql"), messy);
    assert_eq!(read(dir.path(), "good/a.sql"), "SELECT a FROM t;\n");
}

#[test]
fn a_range_that_would_damage_the_rest_is_refused() {
    let text = "SELECT\n    a\n    , b\nFROM t;\n";
    let dir = project(&[(".sqruff", &config("ansi", "layout")), ("a.sql", text)]);
    let args = ["fmt", "--range", "3-3", "--stdin-filepath", "x.sql"];
    let output = with_stdin(dir.path(), &args, text);
    assert_eq!(String::from_utf8_lossy(&output.stdout), text);
    let message = "x.sql needs more than the chosen lines to be formatted";
    assert!(stderr(&output).contains(message), "{}", stderr(&output));
    let output = rasp(dir.path(), &["fmt", "--range", "3-3", "a.sql"]);
    assert_eq!(read(dir.path(), "a.sql"), text);
    assert!(
        shown(&output).contains("a.sql needs more than"),
        "{output:?}"
    );
    let two = "SELECT  a FROM t;\nSELECT  b FROM t;\n";
    let output = with_stdin(
        dir.path(),
        &["fmt", "--range", "2-2", "--stdin-filepath", "x.sql"],
        two,
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "SELECT  a FROM t;\nSELECT b FROM t;\n"
    );
}

#[test]
fn large_file_skip_fail_fails_the_run() {
    let dir = project(&[
        (
            ".sqruff",
            "[sqruff]\nlarge_file_skip_byte_limit = 5\nlarge_file_skip_fail = True\n",
        ),
        ("a.sql", "SELECT a FROM t;\n"),
    ]);
    for (args, code) in [
        (&["fmt", "."][..], 2),
        (&["fmt", "--check", "."], 2),
        (&["lint", "."], 1),
        (&["lint", "--fix", "."], 1),
    ] {
        let output = rasp(dir.path(), args);
        assert_eq!(output.status.code(), Some(code), "{args:?}: {output:?}");
        let shown = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            stderr(&output)
        );
        assert!(
            shown.contains("17 bytes is over the large_file_skip_byte_limit of 5"),
            "{shown}"
        );
    }
}

#[test]
fn files_of_every_shape_are_formatted_once() {
    let ansi = config("ansi", "");
    let postgres = config("postgres", "");
    let files = [
        ("empty.sql", "", ""),
        ("mark.sql", "\u{feff}", "\u{feff}"),
        ("blank.sql", "   \n\n", "\n"),
        ("no end.sql", "SELECT  a FROM t", "SELECT a FROM t\n"),
        (
            "wide.sql",
            "SELECT  'héllo 日本 😀' AS b,c FROM t -- é\n",
            "SELECT 'héllo 日本 😀' AS b, c FROM t -- é\n",
        ),
        (
            "windows.sql",
            "SELECT\r\n    a\r\n    ,b\r\nFROM t WHERE c = 'p\r\nq' AND   d = 2;\r\n",
            "SELECT\r\n    a\r\n    , b\r\nFROM t WHERE c = 'p\r\nq' AND d = 2;\r\n",
        ),
        (
            "nested/pg/cast.sql",
            "SELECT  a::int FROM t WHERE b @> c;\n",
            "SELECT a::int FROM t WHERE b @> c;\n",
        ),
    ];
    let mut all = vec![
        (".sqruff", ansi.as_str()),
        ("nested/pg/.sqruff", postgres.as_str()),
    ];
    all.extend(files.map(|(rel, text, _)| (rel, text)));
    let dir = project(&all);
    let output = rasp(dir.path(), &["fmt", "."]);
    assert!(output.status.success(), "{}", shown(&output));
    for (rel, _, expected) in files {
        assert_eq!(read(dir.path(), rel), expected, "{rel}");
    }
}

#[test]
fn a_file_that_cannot_be_written_is_named_and_the_others_are_fixed() {
    for args in [&["fmt", "."][..], &["lint", "--fix", "."]] {
        let messy = "SELECT  a FROM t;\n";
        let dir = project(&[("a.sql", messy), ("b.sql", messy)]);
        let locked = dir.path().join("a.sql");
        let mut permissions = std::fs::metadata(&locked).unwrap().permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions(&locked, permissions).unwrap();
        let output = rasp(dir.path(), args);
        if read(dir.path(), "a.sql") == messy {
            assert!(shown(&output).contains("a.sql"), "{}", shown(&output));
        }
        assert_eq!(
            read(dir.path(), "b.sql"),
            "SELECT a FROM t;\n",
            "{output:?}"
        );
    }
}

#[cfg(unix)]
#[test]
fn a_link_is_not_replaced_by_a_file() {
    let dir = project(&[("db/a.sql", "SELECT  a FROM t;\n")]);
    std::os::unix::fs::symlink("db/a.sql", dir.path().join("link.sql")).unwrap();
    let output = rasp(dir.path(), &["fmt", "."]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(dir.path().join("link.sql").is_symlink());
    assert_eq!(read(dir.path(), "db/a.sql"), "SELECT a FROM t;\n");
}

#[test]
fn a_setting_inside_the_file_brings_in_no_other_rules() {
    let text =
        "-- sqlfluff:max_line_length:100\nSELECT a,  b c, count(1) FROM t e WHERE x = NULL;\n";
    let dir = project(&[("a.sql", text)]);
    let output = rasp(dir.path(), &["fmt", "."]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(read(dir.path(), "a.sql"), text.replace(",  b", ", b"));
}

#[test]
fn a_backslash_at_the_end_of_a_string_keeps_the_next_string() {
    let text = "SELECT 'C:\\', 'as  x, ' FROM t -- it's\n";
    let dir = project(&[("a.sql", text)]);
    let output = rasp(dir.path(), &["fmt", "."]);
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert_eq!(read(dir.path(), "a.sql"), text);
    let shown = String::from_utf8_lossy(&output.stdout);
    assert!(
        shown.contains("a.sql  formatting would damage line 1"),
        "{shown}"
    );
}

fn fixed(dialect: &str, rules: &str, text: &str) -> String {
    let dir = project(&[(".sqruff", &config(dialect, rules)), ("a.sql", text)]);
    let output = rasp(dir.path(), &["lint", "--fix", "."]);
    assert!(matches!(output.status.code(), Some(0 | 1)), "{output:?}");
    read(dir.path(), "a.sql")
}

#[test]
fn names_keep_their_case_where_it_counts() {
    for (dialect, text) in [
        ("clickhouse", "SELECT toDate(d), lower(y) FROM hits;\n"),
        (
            "clickhouse",
            "CREATE TABLE t (a UInt64, UserID String) ENGINE = MergeTree() ORDER BY tuple();\n",
        ),
        (
            "bigquery",
            "SELECT a FROM d.Orders;\nSELECT b FROM d.users;\n",
        ),
        ("mysql", "SELECT a FROM Users;\nSELECT b FROM orders;\n"),
    ] {
        let result = fixed(dialect, "", text);
        assert_eq!(
            squeezed(&result).replace([' ', ';'], ""),
            squeezed(text).replace([' ', ';'], ""),
            "{dialect}"
        );
    }
}

#[test]
fn an_alias_that_is_used_is_not_removed() {
    for (dialect, text, kept) in [
        ("oracle", "SELECT c.col.a1 FROM demo_tab2 c;\n", "demo_tab2"),
        ("tsql", "SELECT x FROM a t FOR XML AUTO;\n", "FOR XML AUTO"),
        (
            "clickhouse",
            "SELECT a.x FROM a GLOBAL JOIN b ON a.x = b.x;\n",
            "GLOBAL JOIN",
        ),
    ] {
        let result = squeezed(&fixed(dialect, "", text));
        assert!(result.contains(kept), "{dialect}: {result}");
        assert!(!result.contains("demo_tab2;"), "{result}");
        assert!(!result.contains("a FOR XML"), "{result}");
        assert!(!result.contains("AS GLOBAL"), "{result}");
    }
}

#[test]
fn a_string_stays_a_string_with_all_rules() {
    let result = fixed("clickhouse", "all", "CREATE DATABASE db COMMENT 'Hello';\n");
    assert!(result.contains("'Hello'"), "{result}");
}

#[test]
fn a_config_that_sqruff_cannot_use_is_an_error_and_no_crash() {
    for (settings, message) in [
        ("max_line_length = 80.5\n", "max_line_length"),
        ("runaway_limit = nope\n", "runaway_limit"),
        ("[sqruff:indentation]\nindent_unit = nope\n", "indent_unit"),
        (
            "[sqruff:layout:type:comma]\nline_position = natural\n",
            "line_position",
        ),
        (
            "[sqruff:layout:type:nope]\nspacing_before = touch\n",
            "nope",
        ),
    ] {
        let dir = project(&[
            (".sqruff", &format!("[sqruff]\n{settings}")),
            ("a.sql", "SELECT  a FROM t;\n"),
        ]);
        let output = rasp(dir.path(), &["fmt", "."]);
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        let shown = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            stderr(&output)
        );
        assert!(
            shown.contains(message) && !shown.contains("panicked"),
            "{shown}"
        );
    }
    let text = "-- sqlfluff:core:rules:LT01:x\nSELECT  a FROM t;\n";
    let dir = project(&[("a.sql", text)]);
    let output = rasp(dir.path(), &["fmt", "."]);
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(!stderr(&output).contains("panicked"), "{output:?}");
}

#[test]
fn a_bad_config_of_one_folder_does_not_stop_the_others() {
    let messy = "SELECT  a FROM t;\n";
    let dir = project(&[
        ("a.sql", messy),
        ("b/.sqruff", "[sqruff]\ndialect = nope\n"),
        ("b/b.sql", messy),
        ("c/c.sql", messy),
    ]);
    let output = rasp(dir.path(), &["lint", "--fix", "."]);
    assert!(stderr(&output).contains("b/b.sql"), "{}", stderr(&output));
    assert_eq!(read(dir.path(), "a.sql"), "SELECT a FROM t;\n");
    assert_eq!(read(dir.path(), "b/b.sql"), messy);
    assert_eq!(read(dir.path(), "c/c.sql"), "SELECT a FROM t;\n");
}

#[test]
fn columns_with_a_comment_between_them_are_still_split() {
    for text in [
        "SELECT a, /* x */ b, c FROM t;\n",
        "SELECT x, (SELECT 1 /* in */ AS one) AS y, z FROM t;\n",
    ] {
        for result in formatted("ansi", "layout", text) {
            assert!(result.lines().count() > 3, "{result}");
        }
    }
}

#[test]
fn fixes_that_change_the_result_of_a_query_are_only_reported() {
    let kept = [
        (
            "postgres",
            "SELECT a FROM json_to_record('{}') AS x (a int, b text);",
        ),
        (
            "postgres",
            "CREATE VIEW v AS SELECT * FROM foo AS t (c1, c2);",
        ),
        ("postgres", "SELECT a FROM foo AS t FOR UPDATE OF t;"),
        ("duckdb", "SELECT to_json(t) FROM foo AS t;"),
        (
            "tsql",
            "SELECT * FROM (DELETE FROM t OUTPUT DELETED.id) AS x;",
        ),
        ("oracle", "SELECT /*+ INDEX(t foo_ix) */ a FROM foo t;"),
        ("postgres", "SELECT DISTINCT (a, b) FROM t;"),
        (
            "oracle",
            "SELECT po.po_document.PONumber, po.id FROM j_purchaseorder po;",
        ),
        (
            "tsql",
            "SELECT id, name AS FullName FROM people FOR JSON PATH;",
        ),
        (
            "bigquery",
            "SELECT My_Func(a), other.Foo(b), LOWER(c) FROM t;",
        ),
        ("oracle", "INSERT INTO x (p, q) SELECT b + 1, a FROM t;"),
        (
            "postgres",
            "UPDATE t SET (p, q) = (SELECT b + 1, a FROM u);",
        ),
        ("postgres", "SELECT id FROM t WHERE \"user\" = 1;"),
        (
            "postgres",
            "SELECT * FROM a FULL JOIN b USING (id) LEFT JOIN c USING (id);",
        ),
        (
            "postgres",
            "SELECT CASE WHEN a THEN false ELSE true END::text AS x FROM t;",
        ),
        (
            "postgres",
            "SELECT CAST(a AS int)[1], CAST(a AS int) FROM t;",
        ),
        ("sparksql", "ADD JAR '/a.jar';"),
        ("ansi", "SELECT a FROM t WHERE b = NULL;"),
        ("sqlite", "SELECT a FROM t UNION SELECT b FROM u;"),
        (
            "mysql",
            "DELIMITER ;;\nCREATE PROCEDURE p() BEGIN SELECT 1; END;;\nDELIMITER ;",
        ),
        (
            "tsql",
            "SELECT geography::Parse('x') AS g, CAST(a AS Int) AS b FROM t;",
        ),
        ("duckdb", "SELECT DISTINCT (FROM x) FROM t;"),
        ("sqlite", "SELECT id AS id FROM t;"),
        ("sparksql", "SELECT 'a' 'b' FROM t;"),
        ("sparksql", "SELECT `1d` FROM ret;"),
        (
            "sqlite",
            "SELECT CASE WHEN qty THEN TRUE ELSE FALSE END AS q FROM t;",
        ),
        (
            "postgres",
            "ALTER FUNCTION ifnull(a int, b int) OWNER TO x;",
        ),
        ("clickhouse", "SELECT a.x FROM a SEMI JOIN b ON a.x = b.x;"),
        ("snowflake", "SELECT a FROM t, u RIGHT JOIN v ON u.x = v.x;"),
        (
            "sqlite",
            "SELECT id FROM emp WHERE sal > (SELECT avg(sal) FROM emp AS e2 WHERE dept = emp.dept);",
        ),
        (
            "postgres",
            "SELECT id FROM emp WHERE EXISTS (SELECT 1 FROM hr.emp AS e2 WHERE dept = emp.dept);",
        ),
    ];
    let layout = "exclude_rules = LT01,LT02,LT05,LT07,LT08,LT09,LT11,LT14,AL01,RF01,RF02,RF04\n";
    for (dialect, code) in kept {
        let text = format!("{code}\n");
        let config = format!("{}{layout}", config(dialect, "all"));
        let dir = project(&[(".sqruff", &config), ("a.sql", &text)]);
        let output = rasp(dir.path(), &["lint", "--fix", "a.sql"]);
        assert_eq!(read(dir.path(), "a.sql"), text, "{}", shown(&output));
        assert!(!shown(&output).contains("was left alone"), "{output:?}");
    }
    let dir = project(&[
        (".sqruff", &config("postgres", "AL05,CP02,ST08")),
        ("a.sql", "SELECT DISTINCT(a), b, Baz, bar FROM foo AS zz;\n"),
    ]);
    drop(rasp(dir.path(), &["lint", "--fix", "a.sql"]));
    assert_eq!(
        read(dir.path(), "a.sql"),
        "SELECT DISTINCT a, b, baz, bar FROM foo;\n"
    );
}

#[test]
fn placeholders_next_to_an_operator_are_formatted() {
    let config = |style: &str| {
        format!(
            "{}templater = placeholder\n[sqruff:templater:placeholder]\nparam_style = {style}\n",
            config("postgres", "layout")
        )
    };
    let dir = project(&[
        ("s/.sqruff", &config("percent")),
        ("s/a.sql", "SELECT a FROM t WHERE x=%s;\n"),
        ("q/.sqruff", &config("question_mark")),
        ("q/a.sql", "SELECT a FROM t WHERE x=?;\n"),
    ]);
    let output = rasp(dir.path(), &["fmt", "."]);
    assert!(output.status.success(), "{}", shown(&output));
    assert_eq!(
        read(dir.path(), "s/a.sql"),
        "SELECT a FROM t\nWHERE x = %s;\n"
    );
    assert_eq!(
        read(dir.path(), "q/a.sql"),
        "SELECT a FROM t\nWHERE x = ?;\n"
    );
}

#[test]
fn an_unparsable_file_is_named_whatever_the_config_says() {
    let config = format!("{}fix_even_unparsable = True\n", config("ansi", "layout"));
    let text = "SELECT  1;\nSELECT a, from from t ((\n";
    let dir = project(&[(".sqruff", &config), ("bad.sql", text)]);
    for args in [&["fmt", "bad.sql"][..], &["fmt", "--check", "bad.sql"]] {
        let output = rasp(dir.path(), args);
        assert!(shown(&output).contains("bad.sql"), "{output:?}");
        assert_eq!(read(dir.path(), "bad.sql"), text);
    }
}

#[test]
fn a_check_of_a_file_that_cannot_be_parsed_fails() {
    let broken = "SELECT a FROM {{ ref('x') }};\n";
    let dir = project(&[("bad.sql", broken), ("good.sql", "SELECT a FROM t;\n")]);
    let message = "the file could not be parsed as ansi SQL at line 1, so it was not checked";
    for args in [
        &["fmt", "--check", "."][..],
        &["fmt", "--check", "bad.sql"],
        &["fmt", "--diff", "."],
        &["fmt", "-l", "."],
    ] {
        let output = rasp(dir.path(), args);
        assert_eq!(output.status.code(), Some(2), "{args:?}: {output:?}");
        assert!(shown(&output).contains("bad.sql"), "{args:?}: {output:?}");
        assert!(shown(&output).contains(message), "{args:?}: {output:?}");
        assert!(!shown(&output).contains("good.sql"), "{args:?}: {output:?}");
    }
    let args = ["fmt", "--check", "--stdin-filepath", "x.sql"];
    let output = with_stdin(dir.path(), &args, broken);
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(shown(&output).contains(&format!("error: x.sql: {message}")));
    let output = rasp(dir.path(), &["fmt", "--check", "good.sql"]);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
}

#[test]
fn a_check_of_a_range_that_is_refused_fails() {
    let text = "SELECT\n    a\n    , b\nFROM t;\n";
    let dir = project(&[(".sqruff", &config("ansi", "layout")), ("a.sql", text)]);
    let output = rasp(dir.path(), &["fmt", "--check", "--range", "3-3", "a.sql"]);
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    let message = "the file needs more than the chosen lines to be formatted";
    assert!(shown(&output).contains(message), "{output:?}");
    let args = [
        "fmt",
        "--check",
        "--range",
        "3-3",
        "--stdin-filepath",
        "a.sql",
    ];
    let output = with_stdin(dir.path(), &args, text);
    assert_eq!(output.status.code(), Some(2), "{output:?}");
}

#[test]
fn a_refused_fix_says_what_was_refused_and_fails_every_time() {
    let text = "SELECT 'C:\\', 'as  x, ' FROM t -- it's\n";
    let line = "rasp: a.sql: the fixes of sqruff would damage line 1: `-- it' AS s` would appear, so none of them was applied\n";
    for others in [&[][..], &[("b.sql", "SELECT  b FROM t;\n")]] {
        for args in [
            &["lint", "--fix", "."][..],
            &["lint", "--fix", "a.sql"],
            &["lint", "--fix", "--exit-zero", "."],
        ] {
            let mut files = vec![("a.sql", text)];
            files.extend(others);
            let dir = project(&files);
            for _ in 0..2 {
                let output = rasp(dir.path(), args);
                assert_eq!(output.status.code(), Some(2), "{args:?}: {output:?}");
                assert_eq!(stderr(&output).matches(line).count(), 1);
                assert!(!shown(&output).contains("formatting would"), "{output:?}");
                assert_eq!(read(dir.path(), "a.sql"), text);
            }
            if !others.is_empty() && args.contains(&".") {
                assert_eq!(read(dir.path(), "b.sql"), "SELECT b FROM t;\n");
            }
        }
    }
}

#[test]
fn names_keep_their_case_without_a_dialect() {
    let text =
        "SELECT\n    a AS A,\n    Foo,\n    b AS b\nFROM t\nINNER JOIN Bar ON t.id = Bar.id;\n";
    for settings in [
        "",
        "[sqruff]\n",
        "[sqruff]\nrules = all\n",
        "[sqruff]\nrules = CP02,AL09\n",
    ] {
        let dir = project(&[(".sqruff", settings), ("a.sql", text)]);
        for args in [&["lint", "--fix", "."][..], &["fmt", "."]] {
            drop(rasp(dir.path(), args));
            assert_eq!(read(dir.path(), "a.sql"), text, "{settings:?} {args:?}");
        }
    }
    for dialect in [
        "redshift",
        "sparksql",
        "databricks",
        "mysql",
        "tsql",
        "bigquery",
    ] {
        assert_eq!(fixed(dialect, "CP02,AL09", text), text, "{dialect}");
    }
    let folded = fixed("postgres", "CP02", text);
    assert!(
        folded.contains("INNER JOIN bar ON t.id = bar.id"),
        "{folded}"
    );
}

#[test]
fn strings_keep_their_quotes_where_a_setting_can_make_them_names() {
    let text = "SELECT \"a\", 'b', \"c\" FROM t;\n";
    for dialect in [
        "ansi",
        "sparksql",
        "databricks",
        "mysql",
        "mariadb",
        "postgres",
    ] {
        assert_eq!(fixed(dialect, "CV10", text), text, "{dialect}");
    }
    assert_eq!(
        fixed("bigquery", "CV10", text),
        "SELECT \"a\", \"b\", \"c\" FROM t;\n"
    );
}

#[test]
fn columns_named_like_keywords_keep_their_case() {
    let text = "SELECT day, date, value, name FROM t WHERE value = 1;\n";
    for dialect in ["clickhouse", "ansi", "mysql", "bigquery", "tsql", "sqlite"] {
        for result in formatted(dialect, "", text) {
            for name in ["day", "date", "value", "name"] {
                assert!(result.contains(name), "{dialect}: {result}");
            }
            assert!(result.contains("value = 1"), "{dialect}: {result}");
        }
    }
}

#[test]
fn a_type_that_looks_like_a_name_does_not_stop_the_other_fixes() {
    for (dialect, text, fixed) in [
        (
            "bigquery",
            "SELECT a!=1, ARRAY<string>['b'] AS c, CAST(d AS INT64) AS e FROM t;\n",
            "ARRAY<STRING>['b']",
        ),
        (
            "tsql",
            "DECLARE @a AS datetime = GETDATE();\nSELECT b!=1, CAST(b AS INT) FROM t;\n",
            "@a AS DATETIME",
        ),
        (
            "redshift",
            "CREATE EXTERNAL FUNCTION f(varchar)\nRETURNS INT\nIMMUTABLE\nLAMBDA 'f'\nIAM_ROLE 'r';\nSELECT a!=1 FROM t;\n",
            "(VARCHAR)",
        ),
    ] {
        let rules = "[sqruff:rules:capitalisation.types]\nextended_capitalisation_policy = upper\n";
        let settings = format!("{}{rules}", config(dialect, "CP05,CV01"));
        let dir = project(&[(".sqruff", &settings), ("a.sql", text)]);
        let output = rasp(dir.path(), &["lint", "--fix", "."]);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!stderr.contains("damage"), "{dialect}: {stderr}");
        assert!(read(dir.path(), "a.sql").contains(fixed), "{dialect}");
    }
}

#[test]
fn an_argument_named_like_a_keyword_keeps_its_case() {
    let words = [
        "abs", "action", "day", "month", "name", "source", "status", "type", "value",
    ];
    let prior = "SELECT a, (prior + 1) FROM t;\n";
    let columns = words.map(|word| format!("f({word}), g(a, {word}), h({word} = 1)"));
    let text = format!("SELECT {} FROM t;\n", columns.join(", "));
    for dialect in [
        "ansi",
        "bigquery",
        "clickhouse",
        "duckdb",
        "mysql",
        "redshift",
        "sparksql",
        "sqlite",
        "trino",
        "tsql",
    ] {
        for result in formatted(dialect, "", &text) {
            assert_eq!(squeezed(&result), squeezed(&text), "{dialect}");
        }
        for result in formatted(dialect, "CP01", prior) {
            assert_eq!(result.contains("PRIOR"), dialect == "redshift", "{dialect}");
        }
        let dir = project(&[
            (".sqruff", &config(dialect, "CP01")),
            ("a.sql", "SELECT f(a, value) FROM t;\n"),
        ]);
        assert!(
            rasp(dir.path(), &["lint", "."]).status.success(),
            "{dialect}"
        );
    }
}

#[test]
fn keywords_between_names_still_change_their_case() {
    for (dialect, text, fixed) in [
        (
            "bigquery",
            "SELECT * FROM t WHERE a IS NOT distinct FROM b;\n",
            "IS NOT DISTINCT FROM",
        ),
        (
            "ansi",
            "CREATE TABLE a (b INT REFERENCES c (d) ON DELETE RESTRICT on update cascade);\n",
            "ON UPDATE CASCADE",
        ),
        (
            "mysql",
            "SELECT sql_cache * FROM t;\n",
            "SELECT SQL_CACHE *",
        ),
        (
            "clickhouse",
            "create TABLE a (b Int32) engine = Memory;\n",
            "create table a (b Int32)",
        ),
        (
            "bigquery",
            "SELECT DATE_TRUNC(a, month), EXTRACT(day FROM a) FROM t;\n",
            "DATE_TRUNC(a, MONTH), EXTRACT(DAY FROM a)",
        ),
    ] {
        for result in formatted(dialect, "CP01,LT01", text) {
            assert!(squeezed(&result).contains(fixed), "{dialect}: {result}");
        }
    }
}

#[test]
fn a_comment_never_swallows_the_statement_after_it() {
    let text = "SELECT a FROM t;\n\n-- a comment\n; ;SELECT b!=1 FROM t;   ;\n";
    let dir = project(&[(".sqruff", &config("tsql", "all")), ("a.sql", text)]);
    let output = rasp(dir.path(), &["lint", "--fix", "."]);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("`SELECT` would be lost"), "{stderr}");
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(read(dir.path(), "a.sql"), text);
}

#[test]
fn every_keyword_of_a_statement_changes_its_case() {
    let merge = "MERGE INTO a USING b ON a.c = b.c WHEN matched THEN delete;\n";
    let trim = "SELECT TRIM(both FROM a) FROM b;\n";
    let nested = "SELECT * FROM (select * FROM t) AS u;\n";
    let mut checked = 0;
    for dialect in [
        "ansi",
        "bigquery",
        "clickhouse",
        "databricks",
        "duckdb",
        "mysql",
        "redshift",
        "sparksql",
        "teradata",
        "trino",
        "tsql",
    ] {
        for text in [merge, trim, nested] {
            let dir = project(&[(".sqruff", &config(dialect, "CP01")), ("a.sql", text)]);
            let lint = rasp(dir.path(), &["lint", "."]);
            let found = String::from_utf8_lossy(&lint.stdout);
            if found.contains("parse") || !found.contains("CP01") {
                continue;
            }
            checked += 1;
            assert!(
                rasp(dir.path(), &["fmt", "."]).status.success(),
                "{dialect}"
            );
            let result = read(dir.path(), "a.sql");
            for word in ["matched", "delete", "both", "select"] {
                assert!(!result.contains(word), "{dialect}: {result}");
            }
        }
    }
    assert!(checked >= 25, "{checked}");
}

#[test]
fn a_comment_before_distinct_does_not_stop_the_other_fixes() {
    let text = "SELECT\n    -- each user once\n    DISTINCT user_id\nfrom\n    safe_user\n";
    for result in formatted("ansi", "", text) {
        assert!(
            squeezed(&result).contains("-- each user once DISTINCT user_id"),
            "{result}"
        );
        assert!(result.contains("FROM"), "{result}");
    }
}

#[test]
fn an_operator_stays_in_one_piece() {
    for (text, fixed) in [
        (
            "SELECT COUNT(DISTINCT (a || b)) FROM t;\n",
            "DISTINCT a || b",
        ),
        (
            "SELECT COUNT(DISTINCT (a != b)) FROM t;\n",
            "DISTINCT a != b",
        ),
        ("SELECT DISTINCT (a || b) AS x, c FROM t;\n", "a || b"),
        ("SELECT DISTINCT (a>=b) FROM t;\n", "a >= b"),
        (
            "SELECT a::int, CAST(b || c AS text) FROM t;\n",
            "(b || c)::text",
        ),
        (
            "SELECT a::int, CAST(b >= c AS text) FROM t;\n",
            "(b >= c)::text",
        ),
    ] {
        let dir = project(&[(".sqruff", &config("postgres", "all")), ("a.sql", text)]);
        let output = rasp(dir.path(), &["lint", "--fix", "."]);
        assert!(!shown(&output).contains("damage"), "{text}: {output:?}");
        let result = read(dir.path(), "a.sql");
        assert!(squeezed(&result).contains(fixed), "{result}");
    }
}

#[test]
fn operators_of_every_kind_survive_all_rules() {
    for (dialect, text, kept) in [
        ("postgres", "select distinct(a&&b) from t;\n", "a && b"),
        ("postgres", "select distinct(a&&b), c from t;\n", "a && b,"),
        (
            "greenplum",
            "select distinct(x&&array[1]) from t;\n",
            "x && ",
        ),
        ("redshift", "select distinct(a&&b) from t;\n", "a && b"),
        ("oracle", "select distinct(a>=b) from t;\n", "a >= b"),
        ("oracle", "select distinct(a!=b), c from t;\n", "a != b"),
        ("duckdb", "select distinct(a^@b) from t;\n", "^@"),
        (
            "postgres",
            "select t.a from t join u on u.a&<t.a;\n",
            "u.a &< t.a",
        ),
        (
            "postgres",
            "select t.a from t join u on u.a &> t.a;\n",
            "u.a &> t.a",
        ),
        ("sparksql", "set var (a, b) = (select 1, 2);\n", "(a, b)"),
        ("databricks", "select * from t order by :s;\n", ":s"),
        ("databricks", "select * from t group by :s;\n", ":s"),
        (
            "databricks",
            "select a+b as c from t where a in (:s) and x+y>1;\n",
            "a + b as c from t where a in (:s) and x + y > 1",
        ),
        (
            "databricks",
            "select f(:s), a+b from t where a=:s;\n",
            "f(:s), a + b",
        ),
        ("tsql", "select a from t where d>=@s and d<@e;\n", "@e"),
        ("mysql", "select a from t where d>=@s and d<@e;\n", "@e"),
        ("bigquery", "select a from t where d>=@s and d<@e;\n", "@e"),
        (
            "postgres",
            "select a+b from t where a != 2 and b<>-1;\n",
            "a + b from t where a != 2 and b",
        ),
        (
            "databricks",
            "select f(a, :s) from t where a = 1 or :s = 1 and :t is null;\n",
            "f(a, :s) from t where a = 1 or :s = 1 and :t is null",
        ),
        (
            "databricks",
            "select a, :s from t where a in (1, :s);\n",
            "in (1, :s)",
        ),
        (
            "snowflake",
            "select -1::text, a:b.c from t;\n",
            "-1::text, a:b.c",
        ),
    ] {
        let dir = project(&[(".sqruff", &config(dialect, "all")), ("a.sql", text)]);
        for args in [&["fmt", "."][..], &["lint", "--fix", "."]] {
            let output = rasp(dir.path(), args);
            assert!(!shown(&output).contains("damage"), "{text}: {output:?}");
            if args[0] == "lint" {
                let result = squeezed(&read(dir.path(), "a.sql"));
                assert!(result.contains(kept), "{dialect}: {result}");
            }
        }
    }
}

#[test]
fn a_type_of_many_words_is_not_cut() {
    for text in [
        "SELECT CAST(a AS int), b::timestamp AT TIME ZONE 'UTC' AS c FROM t;\n",
        "SELECT CAST(a AS date), (b::timestamptz AT TIME ZONE 'UTC')::date FROM t;\n",
        "SELECT CAST(a AS date), b::interval day FROM t;\n",
    ] {
        for dialect in ["postgres", "duckdb"] {
            for result in formatted(dialect, "CV11", text) {
                assert_eq!(squeezed(&result), squeezed(text), "{dialect}");
            }
        }
    }
}

#[test]
fn words_that_sqruff_takes_for_aliases_stay() {
    for (dialect, text) in [
        ("mysql", "SELECT binary a FROM t;\n"),
        ("ansi", "SELECT unique a FROM t;\n"),
        ("ansi", "SELECT a FROM t final;\n"),
        ("ansi", "SELECT t.a FROM t semi JOIN u USING (a);\n"),
    ] {
        for result in formatted(dialect, "AL01,AL02,AL05,AM05", text) {
            assert_eq!(squeezed(&result), squeezed(text), "{dialect}");
        }
    }
}

#[test]
fn a_hint_keeps_every_byte() {
    for (dialect, hint) in [
        ("sparksql", "/*+ broadcast(T,  u) , Coalesce(3) */"),
        ("databricks", "/*+ repartition(3,A) */"),
        ("oracle", "/*+ index(T  ix) */"),
        ("mysql", "/*+ no_merge(T,u) */"),
    ] {
        let text = format!("select {hint} a,b from t;\n");
        for rules in ["", "all", "CP03,CP05,LT01"] {
            for result in formatted(dialect, rules, &text) {
                assert!(result.contains(hint), "{dialect} {rules}: {result}");
            }
        }
    }
}

#[test]
fn a_comment_stays_between_its_words() {
    let long = "a_very_long_name_of_a_column_that_goes_on, another_long_name_of_a_column";
    let text = format!("SELECT {long} #legacySQL\nFROM t;\n");
    for result in formatted("bigquery", "", &text) {
        let place = |word: &str| result.find(word).unwrap();
        assert!(place("another") < place("#legacySQL"), "{result}");
        assert!(place("#legacySQL") < place("FROM"), "{result}");
    }
    for result in formatted(
        "ansi",
        "layout",
        "SELECT\n    a -- one\n    , b -- two\nFROM t;\n",
    ) {
        assert_eq!(result, "SELECT\n    a, -- one\n    b -- two\nFROM t;\n");
    }
}

#[test]
fn strings_side_by_side_are_not_joined() {
    let long = "a long text that takes a lot of room on this line";
    let text = format!("SELECT '{long}' '{long}' FROM t;\n");
    let dir = project(&[(".sqruff", &config("postgres", "")), ("a.sql", &text)]);
    for args in [&["fmt", "."][..], &["lint", "--fix", "."]] {
        drop(rasp(dir.path(), args));
        assert!(read(dir.path(), "a.sql").contains(&format!("'{long}' '{long}'")));
    }
}

#[test]
fn a_very_large_file_is_named_and_left_by_lint() {
    let large = "INSERT INTO t VALUES (1,  'a');\n".repeat(40_000);
    let dir = project(&[("dump.sql", &large)]);
    let output = rasp(dir.path(), &["lint", "--fix", "."]);
    assert!(stderr(&output).contains("dump.sql"), "{}", stderr(&output));
    assert_eq!(read(dir.path(), "dump.sql"), large);
}

#[test]
fn a_bracketed_query_after_with_does_not_end_the_run() {
    for (text, expected) in [
        (
            "WITH a AS (SELECT 1) (SELECT * FROM a);\n",
            "WITH a AS (SELECT 1)\n\n(SELECT * FROM a);\n",
        ),
        (
            "WITH a AS (SELECT 1)\n(\n    SELECT * FROM a\n)\n",
            "WITH a AS (SELECT 1)\n\n(\n    SELECT * FROM a\n)\n",
        ),
        (
            "WITH a AS (SELECT 1)\n-- note\n(SELECT * FROM a);\n",
            "WITH a AS (SELECT 1)\n\n-- note\n(SELECT * FROM a);\n",
        ),
        (
            "CREATE VIEW v AS WITH a AS (SELECT 1) (SELECT * FROM a);\n",
            "CREATE VIEW v AS WITH a AS (SELECT 1)\n\n(SELECT * FROM a);\n",
        ),
    ] {
        for dialect in ["ansi", "postgres", "mysql", "snowflake", "bigquery"] {
            for made in formatted(dialect, "", text) {
                assert_eq!(made, expected, "{dialect}");
            }
        }
    }
}

#[test]
fn brackets_that_belong_to_a_statement_are_not_removed() {
    for (dialect, text) in [
        ("sparksql", "SET VAR (a, b) = (SELECT 1, 2);\n"),
        (
            "postgres",
            "ALTER TABLE t ADD PROJECTION p (SELECT a ORDER BY b);\n",
        ),
        ("bigquery", "CREATE TABLE a LIKE b (SELECT 1);\n"),
    ] {
        assert_eq!(fixed(dialect, "CV07", text), text);
    }
    assert_eq!(
        fixed("postgres", "CV07", "(SELECT 1);\n(SELECT 2);\n"),
        "SELECT 1;\nSELECT 2;\n"
    );
}

#[test]
fn a_line_break_does_not_count_as_a_type() {
    let text = "DROP FUNCTION IF EXISTS some_rather_long_schema_name.contains_any_hashes(bloom1, bigint[]);\n";
    let expected = "DROP FUNCTION IF EXISTS some_rather_long_schema_name.contains_any_hashes(\n    bloom1, bigint[]\n);\n";
    assert_eq!(fixed("postgres", "", text), expected);
    assert_eq!(fixed("postgres", "", expected), expected);
}

#[test]
fn no_statement_ends_the_run() {
    let require = "[sqruff:indentation]\nimplicit_indents = require\n";
    for (dialect, rules, more, text) in [
        ("postgres", "", "", "SELECT DISTINCT\n( a) FROM t\n"),
        ("postgres", "", "", "SELECT DISTINCT  \n(\ta) FROM t\n"),
        ("postgres", "", "", "SELECT DISTINCT\n( -- c\n a ) FROM t\n"),
        ("postgres", "", require, "SELECT a FROM  \nt\n"),
        (
            "postgres",
            "all",
            "",
            "SELECT cast(a AS int), b::int::text FROM t;\n",
        ),
        ("sparksql", "all", "", "SELECT \"a\", ''''\n"),
        ("sparksql", "all", "", "SELECT 'a', \"\"\"\"\n"),
        ("postgres", "all", "", "SELECT CASE ELSE 1 END\n"),
        ("postgres", "all", "", "SELECT CASE\nEND FROM t\n"),
    ] {
        let config = config(dialect, rules);
        let config = format!("{config}\n{more}");
        for args in [["fmt", "."].as_slice(), &["lint"], &["lint", "--fix"]] {
            let dir = project(&[(".sqruff", &config), ("a.sql", text)]);
            let code = rasp(dir.path(), args).status.code();
            assert!(
                code.is_some_and(|code| code < 2),
                "{args:?} {text}: {code:?}"
            );
        }
    }
}

#[test]
fn a_cast_of_a_cast_is_fixed() {
    assert_eq!(
        fixed(
            "postgres",
            "CV11,LT05",
            "SELECT cast(a AS int), b::int::text FROM t;\n"
        ),
        "SELECT cast(a AS int), cast(cast(b as int) as text) FROM t;\n"
    );
}

#[test]
fn a_remainder_of_brackets_is_no_placeholder() {
    for dialect in ["postgres", "mysql", "bigquery"] {
        for end in [" FROM t;\n", "and b FROM t;\n"] {
            assert_eq!(
                formatted(dialect, "", &format!("SELECT 5 %(a){end}")),
                formatted(dialect, "", &format!("SELECT 5 % (a){end}")),
            );
        }
    }
}

#[test]
fn a_wrong_value_of_an_option_is_an_error_and_no_crash() {
    for (section, setting) in [
        ("rules:layout.long_lines", "ignore_comment_lines = foo"),
        ("rules:capitalisation.keywords", "ignore_words = 1"),
        ("rules:capitalisation.keywords", "ignore_words_regex = ["),
        (
            "rules:references.special_chars",
            "additional_allowed_characters = 1",
        ),
        (
            "rules:convention.quoted_literals",
            "preferred_quoted_literal_style = both",
        ),
        (
            "rules:convention.casting_style",
            "preferred_type_casting_style = foo",
        ),
        ("rules:convention.count_rows", "prefer_count_1 = foo"),
        ("rules:structure.subquery", "forbid_subquery_in = foo"),
        (
            "rules:ambiguous.column_references",
            "group_by_and_order_by_style = foo",
        ),
        ("rules:aliasing.table", "aliasing = foo"),
        ("rules", "single_table_references = 1"),
        ("layout:type:where_clause", "keyword_line_position = foo"),
    ] {
        let settings = format!("[sqruff:{section}]\n{setting}\n");
        let config = format!("{}\n{settings}", config("postgres", "all"));
        let dir = project(&[(".sqruff", &config), ("a.sql", "SELECT 1;\n")]);
        for args in [["fmt", "."].as_slice(), &["lint"], &["lint", "--fix"]] {
            let output = rasp(dir.path(), args);
            let key = setting.split(' ').next().unwrap();
            let name = section.rsplit(':').next().unwrap();
            let expected = format!("the config of sqruff sets {key} in {name} to ");
            let code = output.status.code();
            assert_eq!(
                code,
                Some(if args[0] == "fmt" { 2 } else { 0 }),
                "{setting}"
            );
            assert!(
                shown(&output).contains(&expected),
                "{expected}: {}",
                shown(&output)
            );
        }
    }
}

#[test]
fn a_moved_comment_does_not_swallow_distinct() {
    let text = "SELECT DISTINCT (a_long_column), another_column FROM t -- a comment\n";
    for text in formatted("ansi", "core\nmax_line_length = 25", text) {
        let code = text.split("--").next().unwrap();
        assert!(code.contains("DISTINCT"), "{text}");
        assert!(text.ends_with("-- a comment\n"), "{text}");
    }
}

#[test]
fn a_second_fix_changes_nothing() {
    for (dialect, text) in [
        ("doris", "select(SELECT\n1 fromo where'b'\n)\n"),
        (
            "materialize",
            "Select V in(select 1 from s\n/*\n*/a where\tb),case when\"Q\"then(L)when(n)then m(/**/)end\n",
        ),
        (
            "postgres",
            "SELECT hasnt_schema('partman_test', 'Ensure partman_test schema has been dropped');\n",
        ),
        (
            "sparksql",
            "SELECT a FROM (SELECT\n    'some text that is about as long as a line of the file can be'\nFROM t) AS q\n",
        ),
    ] {
        let once = fixed(dialect, "all", text);
        assert_eq!(fixed(dialect, "all", &once), once);
        assert!(!once.contains("\n\n"), "{once}");
    }
}

#[test]
fn a_single_column_gets_no_empty_line_behind_it() {
    for dialect in ["sparksql", "databricks", "postgres"] {
        for text in formatted(dialect, "all", "SELECT\n    a\nFROM t;\n") {
            assert_eq!(text, "SELECT a\nFROM t;\n", "{dialect}");
        }
    }
}

#[test]
fn brackets_of_distinct_with_a_comment_are_reported_and_stay() {
    for text in [
        "SELECT DISTINCT (\n    a -- c\n) FROM t;\n",
        "SELECT DISTINCT (\n    -- c\n    a\n) FROM t;\n",
    ] {
        let dir = project(&[(".sqruff", &config("postgres", "ST08")), ("a.sql", text)]);
        let output = rasp(dir.path(), &["lint", "--fix"]);
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert!(shown(&output).contains("sqruff/ST08"), "{output:?}");
        assert_eq!(read(dir.path(), "a.sql"), text);
    }
}

#[test]
fn a_function_with_a_comment_before_its_brackets_is_fixed() {
    assert_eq!(
        fixed("mariadb", "CP03", "SELECT sum(a), NVL -- c\n(1) FROM t;\n"),
        "SELECT sum(a), nvl -- c\n(1) FROM t;\n"
    );
}

#[test]
fn brackets_are_only_removed_in_pairs() {
    let config = config("postgres", "all\ntemplater = placeholder");
    let config = format!("{config}\n[sqruff:templater:placeholder]\nparam_style = colon\n");
    let text = "SELECT DISTINCT (a), :x FROM t;\n";
    let dir = project(&[(".sqruff", &config), ("a.sql", text)]);
    let output = rasp(dir.path(), &["lint", "--fix"]);
    assert!(shown(&output).contains("sqruff/ST08"), "{output:?}");
    assert_eq!(
        read(dir.path(), "a.sql"),
        "SELECT DISTINCT\n    (a),\n    :x\nFROM t;\n"
    );
}

#[test]
fn values_that_sqruff_reads_are_accepted() {
    for (section, setting) in [
        ("references.keywords", "quoted_identifiers_policy = none"),
        ("references.consistent", "single_table_references = None"),
        ("capitalisation.keywords", "ignore_words = true"),
        ("L014", "extended_capitalisation_policy = 1"),
    ] {
        let config = config("postgres", "all");
        let config = format!("{config}\n[sqruff:rules:{section}]\n{setting}\n");
        let dir = project(&[(".sqruff", &config), ("a.sql", "SELECT  1;\n")]);
        let output = rasp(dir.path(), &["fmt", "."]);
        assert!(output.status.success(), "{}", shown(&output));
        assert_eq!(read(dir.path(), "a.sql"), "SELECT 1;\n");
    }
}

#[test]
fn a_line_with_noqa_stays_one_line() {
    let line = "SELECT DISTINCT MyCol, b, count(1) from t; -- noqa: CP01,CP02,CV04\n";
    let text = format!("{line}SELECT a, b from t;\n");
    for made in formatted("postgres", "all", &text) {
        assert!(made.starts_with(line), "{made}");
        assert_eq!(made.lines().count(), 5, "{made}");
    }
}

#[test]
fn a_text_with_a_wrong_escape_character_does_not_end_the_run() {
    let dir = project(&[
        (".sqruff", &config("postgres", "")),
        ("a.sql", "SELECT U&'a' UESCAPE x;\n"),
        ("c.sql", "SELECT U&'a' UESCAPE"),
        ("b.sql", "SELECT  U&'a' UESCAPE '!';\n"),
    ]);
    let output = rasp(dir.path(), &["fmt", "."]);
    assert!(shown(&output).contains("a.sql"), "{output:?}");
    assert_eq!(read(dir.path(), "b.sql"), "SELECT U&'a' UESCAPE '!';\n");
}

#[test]
fn an_operator_without_a_right_side_does_not_end_the_run() {
    let text = "ALTER SCHEMA s1 SET RAW_SIZE_LIMIT = p1*1024;\n";
    let dir = project(&[(".sqruff", &config("exasol", "all")), ("a.sql", text)]);
    drop(rasp(dir.path(), &["lint"]));
}

fn with_placeholders(values: &str) -> String {
    let config = config("postgres", "all\ntemplater = placeholder");
    format!("{config}\n[sqruff:templater:placeholder]\nparam_style = colon\n{values}")
}

#[test]
fn a_placeholder_keeps_the_name_of_its_column() {
    let text = "SELECT\n    :user_id AS user_id,\n    x.b\nFROM x;\n";
    let dir = project(&[(".sqruff", &with_placeholders("")), ("a.sql", text)]);
    drop(rasp(dir.path(), &["lint", "--fix"]));
    assert_eq!(read(dir.path(), "a.sql"), text);
}

#[test]
fn a_placeholder_with_brackets_in_its_value_stops_no_fix() {
    let text = "SELECT a\nFROM t\nWHERE b IN :ids AND a <> 1 AND c != 2;\n";
    let config = with_placeholders("ids = (1, 2)\n");
    let dir = project(&[(".sqruff", &config), ("a.sql", text)]);
    let output = rasp(dir.path(), &["lint", "--fix"]);
    assert_ne!(output.status.code(), Some(2), "{output:?}");
    assert_eq!(read(dir.path(), "a.sql"), text.replace("!=", "<>"));
}

#[test]
fn more_statements_that_do_not_end_the_run() {
    for (dialect, text) in [
        (
            "clickhouse",
            "SELECT count(CASE WHEN end >= start THEN 1 END) AS n FROM t;\n",
        ),
        ("clickhouse", "SELECT CASE END FROM t;\n"),
        ("mysql", "SET @a = ?;\n"),
        (
            "snowflake",
            "declare e exception (-20001.1);\nbegin return 1; end;\n",
        ),
        ("oracle", ":=\n  emp_rec2\n"),
    ] {
        let dir = project(&[(".sqruff", &config(dialect, "all")), ("a.sql", text)]);
        for args in [&["lint"][..], &["fmt"], &["lint", "--fix"]] {
            drop(rasp(dir.path(), args));
        }
    }
}

#[test]
fn a_name_of_a_function_without_a_call_keeps_its_case() {
    for dialect in ["mysql", "tsql", "sparksql", "postgres"] {
        let text = "DROP FUNCTION IF EXISTS myAvg;\nSELECT COUNT(*), sum(a) FROM e;\n";
        assert_eq!(
            fixed(dialect, "CP03", text),
            text.replace("sum", "SUM"),
            "{dialect}"
        );
    }
    let text = "SELECT COUNT(*) FROM fnSplit(@x, ',') AS s;\n";
    assert_eq!(fixed("tsql", "CP03", text), text);
}

#[test]
fn one_fix_beside_a_comment_does_not_stop_the_others() {
    let text = "SELECT\n    a,\n    CASE\n        WHEN b = 1 THEN c -- first\n        ELSE NULL -- never\n    END AS x\nFROM t\nWHERE a != 1 AND b <> 1;\n";
    let made = fixed("postgres", "ST01,CV01", text);
    assert_eq!(made, text.replace("<>", "!="));
    let text = "SELECT m2\nFROM\n    t1 -- c78\n    AS z4,\n    ct1 AS x\n;\n";
    let made = fixed("postgres", "AL05", text);
    assert_eq!(made, text.replace("ct1 AS x", "ct1"));
}

#[test]
fn a_byte_order_mark_does_not_hide_a_setting() {
    let text = "\u{feff}-- sqlfluff:rules:capitalisation.keywords:capitalisation_policy:upper\nselect a from t;\n";
    for made in formatted("postgres", "", text) {
        assert_eq!(made, text.replace("select a from", "SELECT a FROM"));
    }
}

#[test]
fn lines_around_noqa_keep_a_sensible_indentation() {
    let kept = [
        "CREATE TABLE users (id int, -- noqa: CP05\n    name text,\n    email text,\n    age int\n);\n",
        "SELECT u.id\nFROM users AS u\nWHERE u.id = 1 -- noqa: RF01\n    AND u.name = 'x'\n    AND u.email = 'y'\n    AND u.age = 3;\n",
        "SELECT a, -- noqa: CP02\n    b,\n    c,\n    d\nFROM t;\n",
        "SELECT a, -- noqa: CP02\n    -- about b\n    b,\n    /* more\n    lines */\n    c,\n    d\nFROM t;\n",
        "SELECT a, -- noqa: CP02\n    coalesce(\n        b,\n        c\n    ) AS b,\n    d\nFROM t;\n",
        "SELECT coalesce(a, -- noqa: CP02\n        b\n    ) AS x,\n    d,\n    e\nFROM t;\n",
        "SELECT a, -- noqa: CP02\n    CASE WHEN x THEN 1 -- noqa: CP02\n        WHEN y THEN 2\n        WHEN z THEN 3\n    END AS q,\n    d\nFROM t;\n",
        "SELECT a\nFROM t\nWHERE a = 1 -- noqa: CP02\n    AND b IN (\n        SELECT c\n        FROM u\n    )\n    AND d = 3;\n",
        "SELECT a, -- noqa\n    b,\n    coalesce(\n        c,\n        d\n    ) AS c,\n    -- the last\n    d\nFROM t;\n",
        "SELECT\n    x,\n    -- noqa: disable=all\n    a,   b,   c,\n    dd,  ee, ff,\n    -- noqa: enable=all\n    y\nFROM t;\n",
        "SELECT a\nFROM t\nWHERE\n    x = 1 and -- noqa: CP01\n    y = 2;\n",
    ];
    let other = "SELECT a, b FROM t;\n";
    for text in kept {
        for made in formatted("postgres", "all", &format!("{text}{other}")) {
            assert_eq!(made, format!("{text}SELECT\n    a,\n    b\nFROM t;\n"));
        }
    }
    let laid_out = [
        (
            "SELECT\n    a, -- noqa: CP02\n  b,\n    noqa_flag, c\nFROM t;\n",
            "SELECT\n    a, -- noqa: CP02\n    b,\n    noqa_flag,\n    c\nFROM t;\n",
        ),
        (
            "SELECT 1;\n    SELECT a, -- noqa: CP02\n        b,\n        c\n    FROM t;\n",
            "SELECT 1;\nSELECT a, -- noqa: CP02\n    b,\n    c\nFROM t;\n",
        ),
        (
            "SELECT a, b -- noqa: LT09\n    FROM t\n  WHERE x = 1\n        AND y = 2;\n",
            "SELECT a, b -- noqa: LT09\nFROM t\nWHERE\n    x = 1\n    AND y = 2;\n",
        ),
        (
            "SELECT\n    a, -- noqa\nb,\nc\nFROM t;\n",
            "SELECT\n    a, -- noqa\n    b,\n    c\nFROM t;\n",
        ),
        (
            "SELECT a, b -- see the noqa docs\nFROM t;\n",
            "SELECT\n    a,\n    b -- see the noqa docs\nFROM t;\n",
        ),
    ];
    for (text, expected) in laid_out {
        for made in formatted("postgres", "all", text) {
            assert_eq!(made, expected);
        }
    }
}

#[test]
fn only_the_missing_line_break_is_reported_and_not_the_lines_after_it() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join(".sqruff"),
        "[sqruff]\ndialect = postgres\nrules = LT02\n",
    )
    .unwrap();
    for text in [
        "SELECT a,\n    b,\n    c,\n    d\nFROM t;\n",
        "SELECT a\nFROM t\nWHERE x = 1\n    AND y = 2\n    AND z = 3\n    AND w = 4;\n",
        "SELECT a,\n    -- about b\n    b,\n    c\nFROM t;\n",
        "SELECT a\nFROM t\nWHERE a = 1\n    AND b IN (\n        SELECT c\n        FROM u\n    )\n    AND d = 3;\n",
    ] {
        std::fs::write(dir.path().join("a.sql"), text).unwrap();
        let output = rasp(dir.path(), &["lint", "--output-format", "concise", "a.sql"]);
        assert_eq!(output.status.code(), Some(1));
        let output = shown(&output);
        assert_eq!(output.matches("LT02").count(), 1, "{output}");
        assert!(output.contains("Expected line break"), "{output}");
    }
}

#[test]
fn a_line_without_a_place_for_its_break_does_not_end_the_run() {
    let text = "WITH all_sales(SELECT(SELECT(())      FROM(((store_sales\nJOIN(\"i_item_sk\"))JOIN(\"ws_sold_date_sk\"))JOIN web_returns ON(\"wr_order_number\")AND(\"ws_item_sk\"))()))SELECT";
    let dir = project(&[
        (
            ".sqruff",
            "[sqruff]\ndialect = trino\nrules = LT02\n[sqruff:indentation]\nindented_joins = True\nindented_on_contents = False\n",
        ),
        ("a.sql", text),
    ]);
    for args in [&["lint"][..], &["fmt", "--check"], &["lint", "--fix"]] {
        let output = rasp(dir.path(), args);
        assert!(output.status.code().is_some_and(|code| code < 3));
        assert!(args != ["lint"] || shown(&output).contains("LT02"));
    }
}
