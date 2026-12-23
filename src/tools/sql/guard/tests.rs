use std::sync::{Arc, Mutex};

use hashbrown::HashSet;
use sqruff_lib::core::config::FluffConfig;
use sqruff_lib_core::dialects::init::DialectKind;

use super::{Allowed, Case, compare, keeps_operators};

fn config(dialect: DialectKind) -> Arc<FluffConfig> {
    static KNOWN: Mutex<Vec<(DialectKind, Arc<FluffConfig>)>> = Mutex::new(Vec::new());
    let mut known = KNOWN.lock().unwrap();
    if let Some((_, config)) = known.iter().find(|(name, _)| *name == dialect) {
        return Arc::clone(config);
    }
    let config = Arc::new(FluffConfig::from_kwargs(Some(dialect), None, None));
    known.push((dialect, Arc::clone(&config)));
    config
}

fn check(dialect: DialectKind, before: &str, after: &str) -> Result<(), String> {
    check_with(dialect, Case::Keywords, before, after)
}

fn check_with(dialect: DialectKind, case: Case, before: &str, after: &str) -> Result<(), String> {
    let config = config(dialect);
    let allowed = Allowed {
        dialect: config.get_dialect(),
        case,
        placeholders: false,
        keywords: Some(&HashSet::new()),
    };
    compare(before, after, &allowed).map_err(|difference| difference.to_string())
}

const SAME: &[(DialectKind, &str, &str)] = &[
    (
        DialectKind::Ansi,
        "SELECT 'it\\'s' AS a,  'b\\'s' AS b",
        "SELECT 'it\\'s' AS a, 'b\\'s' AS b",
    ),
    (DialectKind::Mysql, "select N'x'", "select n'x'"),
    (
        DialectKind::Clickhouse,
        "select a from t where b in (1)",
        "SELECT a FROM t WHERE b IN (1)",
    ),
    (
        DialectKind::Bigquery,
        "select a-b from t",
        "select a - b from t",
    ),
    (
        DialectKind::Ansi,
        "select a,b from t",
        "SELECT\n    a, b\nFROM t\n",
    ),
    (
        DialectKind::Ansi,
        "select a -- c\n, b",
        "select a, -- c\n b",
    ),
    (
        DialectKind::Ansi,
        "select a, -- c\n b -- d\n",
        "select a -- c\n , b -- d\n",
    ),
    (
        DialectKind::Ansi,
        "select a -- c\n -- d\n and b",
        "select a and -- c\n -- d\n b",
    ),
    (
        DialectKind::Postgres,
        "select 'a'\n'b'",
        "select\n    'a'\n    'b'",
    ),
    (
        DialectKind::Bigquery,
        "select date_diff(a, b, day), extract(day from c), current_date, true",
        "SELECT date_diff(a, b, DAY), extract(DAY FROM c), CURRENT_DATE, TRUE",
    ),
    (
        DialectKind::Tsql,
        "select datediff(day, a, b), cast(a as date) from t order by a desc",
        "SELECT datediff(DAY, a, b), cast(a AS DATE) FROM t ORDER BY a DESC",
    ),
    (
        DialectKind::Postgres,
        "select day, date, value from t",
        "select DAY, DATE, VALUE from t",
    ),
    (
        DialectKind::Ansi,
        "select 'it\\'s'  , b",
        "select 'it\\'s', b",
    ),
    (DialectKind::Ansi, "select 'c:\\'  , b", "select 'c:\\', b"),
    (DialectKind::Ansi, "select a=-1", "select a = -1"),
    (DialectKind::Postgres, "select a=-1", "select a = -1"),
    (
        DialectKind::Postgres,
        "select $$a  b$$  ,c",
        "select $$a  b$$, c",
    ),
    (
        DialectKind::Hive,
        "a array<array<int>>",
        "a array<\n array<int>\n>",
    ),
    (DialectKind::Hive, "SET a.b = x-y ;", "SET a.b=x-y;"),
    (DialectKind::Tsql, "select 1\nGO\n", "select 1\ngo\n"),
    (
        DialectKind::Snowflake,
        "select seq.nextval",
        "select seq.NEXTVAL",
    ),
    (DialectKind::Mysql, "select count (*)", "select count(*)"),
    (
        DialectKind::Ansi,
        "/* a\n   b */ select 1",
        "/* a\nb */\nselect 1",
    ),
    (
        DialectKind::Ansi,
        "select 1\r\n-- c\r\n",
        "select 1\n-- c\n",
    ),
];

const DIFFERENT: &[(DialectKind, &str, &str)] = &[
    (
        DialectKind::Sparksql,
        "select /*+ a(1,b c) */ d",
        "select /*+ a(1, b c) */ d",
    ),
    (
        DialectKind::Oracle,
        "select /*+ index(T ix) */ d",
        "select /*+ INDEX(T ix) */ d",
    ),
    (
        DialectKind::Oracle,
        "select --+ index(T ix)\n d",
        "select --+ INDEX(T ix)\n d",
    ),
    (
        DialectKind::Clickhouse,
        "select day, date, value from t",
        "SELECT DAY, DATE, VALUE FROM t",
    ),
    (
        DialectKind::Clickhouse,
        "select a from t where value = 1",
        "SELECT a FROM t WHERE VALUE = 1",
    ),
    (DialectKind::Clickhouse, "select value", "select VALUE"),
    (
        DialectKind::Clickhouse,
        "select a as date from key",
        "select a as DATE from key",
    ),
    (
        DialectKind::Bigquery,
        "select date_diff(day, b, day)",
        "select date_diff(DAY, b, day)",
    ),
    (
        DialectKind::Mysql,
        "select a from status where a = 1",
        "select a from STATUS where a = 1",
    ),
    (DialectKind::Ansi, "select name, b", "select NAME, b"),
    (
        DialectKind::Bigquery,
        "select #legacySQL\n a",
        "#legacySQL\nselect a",
    ),
    (
        DialectKind::Ansi,
        "select a -- c\n, b",
        "select -- c\n a, b",
    ),
    (
        DialectKind::Ansi,
        "select a -- c\n , b, d",
        "select a , b, -- c\n d",
    ),
    (
        DialectKind::Ansi,
        "select a -- c\n , b -- d\n from t",
        "select a , -- c\n -- d\n b from t",
    ),
    (
        DialectKind::Ansi,
        "select f(a -- c\n) from t",
        "select f(a) -- c\n from t",
    ),
    (DialectKind::Postgres, "select 'a' 'b'", "select 'a'\n'b'"),
    (
        DialectKind::Postgres,
        "select 'a' /* c\n */ 'b'",
        "select 'a' /* c\n */\n'b'",
    ),
    (
        DialectKind::Ansi,
        "select 'C:\\', 'as  x, ' from t -- it's",
        "select 'C:\\', ' as x, ' from t -- it' s",
    ),
    (
        DialectKind::Athena,
        "select 'C:\\', 'as  x, ' from t -- it's",
        "select 'C:\\', ' as x, ' from t -- it' s",
    ),
    (
        DialectKind::Databricks,
        "select r'C:\\', 'as  x, ' from t -- it's",
        "select r'C:\\', ' as x, ' from t -- it' s",
    ),
    (
        DialectKind::Clickhouse,
        "select a order by tuple()",
        "select a order by TUPLE()",
    ),
    (
        DialectKind::Clickhouse,
        "create table t (a String)",
        "create table t (a STRING)",
    ),
    (
        DialectKind::Clickhouse,
        "insert into t format CSV\n1,2",
        "insert into t format CSV\n1, 2",
    ),
    (DialectKind::Postgres, "select E'a'\n'b'", "select E'a' 'b'"),
    (
        DialectKind::Postgres,
        "\\copy t from stdin\n1  2\n\\.\n",
        "\\copy t from stdin\n1 2\n\\.\n",
    ),
    (
        DialectKind::Tsql,
        "select 1\nGO -- c\nselect 2",
        "select 1 GO -- c\nselect 2",
    ),
    (
        DialectKind::Oracle,
        "exec foo(1)\nselect 1;",
        "exec foo(1) select 1;",
    ),
    (
        DialectKind::Sqlite,
        ".mode csv\nselect 1;",
        ".mode csv select 1;",
    ),
    (
        DialectKind::Snowflake,
        "!set x=true\nselect 1;",
        "!set x=true select 1;",
    ),
    (
        DialectKind::Hive,
        "ADD JAR /tmp/my-lib.jar;",
        "ADD JAR /tmp/my - lib.jar;",
    ),
    (
        DialectKind::Bigquery,
        "select a from my-proj.d.t",
        "select a from my - proj.d.t",
    ),
    (
        DialectKind::Mysql,
        "create table count (a int)",
        "create table count(a int)",
    ),
    (DialectKind::Ansi, "{%- if x -%}", "{% - if x -%}"),
    (
        DialectKind::Doris,
        "select a --b\nfrom t",
        "select a - -b\nfrom t",
    ),
    (
        DialectKind::Ansi,
        "select -- c\n a\nfrom t",
        "select -- c a\nfrom t",
    ),
    (DialectKind::Ansi, "select a", "select A"),
    (DialectKind::Ansi, "select t.date", "select t.DATE"),
    (DialectKind::Ansi, "select 'a  b'", "select 'a b'"),
    (DialectKind::Ansi, "select 'a\r\nb'", "select 'a\nb'"),
    (
        DialectKind::Ansi,
        "select 1; -- c\nselect 2;",
        "-- c\nselect 1;\nselect 2;",
    ),
    (DialectKind::Ansi, "select a /* c */", "select a"),
    (DialectKind::Ansi, "select a", "select a -- c"),
    (DialectKind::Ansi, "select a <= b", "select a < = b"),
    (DialectKind::Ansi, "select 1", "select 1 1"),
    (
        DialectKind::Postgres,
        "select a operator(p.<%) b",
        "select a operator(p.< %) b",
    ),
    (
        DialectKind::Postgres,
        "create operator <~>",
        "create operator < ~>",
    ),
    (DialectKind::Postgres, "select 'a'\n'b'", "select 'a' 'b'"),
    (DialectKind::Postgres, "select e'a'", "select e 'a'"),
    (
        DialectKind::Postgres,
        "\\echo a  b\nselect 1",
        "\\echo a b\nselect 1",
    ),
    (
        DialectKind::Postgres,
        "COPY t FROM stdin;\na  b\n\\.\nselect 1;",
        "COPY t FROM stdin;\na b\n\\.\nselect 1;",
    ),
    (DialectKind::Hive, "SET a.b=x-y;", "SET a.b=x - y;"),
    (DialectKind::Impala, "SET a=x-y;", "SET a=x - y;"),
    (
        DialectKind::Tsql,
        "select 1\nGO\nselect 2",
        "select 1 GO\nselect 2",
    ),
    (DialectKind::Tsql, "select [a  b]", "select [a b]"),
    (
        DialectKind::Oracle,
        "PROMPT it's  here\nselect 1;",
        "PROMPT it's here\nselect 1;",
    ),
    (
        DialectKind::Oracle,
        "SET ECHO ON\nSET VERIFY OFF\n",
        "SET ECHO ON SET VERIFY OFF\n",
    ),
    (
        DialectKind::Oracle,
        "begin null; end;\n/\nselect 1;",
        "begin null; end; /\nselect 1;",
    ),
    (
        DialectKind::Oracle,
        "select q'[it's  a]' from t",
        "select q'[it's a]' from t",
    ),
    (DialectKind::Mysql, "select count(*)", "select count (*)"),
    (
        DialectKind::Mysql,
        "create user 'a'@'b'",
        "create user 'a' @'b'",
    ),
    (
        DialectKind::Mysql,
        "/*!40101 SET a=1 */;",
        "/*!40101  SET a=1 */;",
    ),
    (
        DialectKind::Mysql,
        "DELIMITER ;\nselect 1",
        "DELIMITER;\nselect 1",
    ),
    (DialectKind::Mysql, "select 1 # c\n, 2", "select 1 # c, 2"),
    (
        DialectKind::Snowflake,
        "select 1 // c\n, 2",
        "select 1 // c, 2",
    ),
    (
        DialectKind::Bigquery,
        "select '''a  'b'''",
        "select '''a 'b'''",
    ),
];

#[test]
fn a_change_of_layout_is_no_difference() {
    for (dialect, before, after) in SAME {
        assert_eq!(check(*dialect, before, after), Ok(()), "{before}");
        assert_eq!(check(*dialect, before, before), Ok(()), "{before}");
    }
}

#[test]
fn a_change_of_the_code_is_a_difference() {
    for (dialect, before, after) in DIFFERENT {
        assert!(check(*dialect, before, after).is_err(), "{before}");
        assert_eq!(check(*dialect, before, before), Ok(()), "{before}");
    }
}

#[test]
fn a_difference_names_its_line() {
    assert_eq!(
        check(
            DialectKind::Ansi,
            "select 1;\nselect a",
            "select 1;\nselect b"
        ),
        Err("line 2: `a` would become `b`".to_owned())
    );
    assert_eq!(
        check(
            DialectKind::Ansi,
            "select 1;\n\nselect a",
            "select 1;\n\nselect"
        ),
        Err("line 3: `a` would be lost".to_owned())
    );
}

#[test]
fn a_moved_comment_is_named() {
    assert_eq!(
        check(DialectKind::Bigquery, "select #x\n a", "#x\nselect a"),
        Err("line 1: `#x` would move to another place".to_owned())
    );
    assert_eq!(
        check(
            DialectKind::Ansi,
            "select 1;\nselect a -- c",
            "select 1;\nselect a"
        ),
        Err("line 2: `-- c` would be lost".to_owned())
    );
    assert_eq!(
        check(DialectKind::Ansi, "select a", "select a -- c"),
        Err("line 1: `-- c` would appear".to_owned())
    );
}

#[test]
fn the_case_of_a_hint_never_changes() {
    for case in [Case::Keywords, Case::Calls, Case::Any] {
        let hint = check_with(
            DialectKind::Oracle,
            case,
            "select /*+ a(b) */ c",
            "select /*+ A(b) */ c",
        );
        assert!(hint.is_err(), "{case:?}");
    }
}

#[test]
fn long_lines_are_compared_in_linear_time() {
    let texts = [
        (DialectKind::Ansi, "(1, 'a'), ".repeat(100_000)),
        (DialectKind::Tsql, "[a ".repeat(100_000)),
        (DialectKind::Ansi, "{{ ${ $( ".repeat(50_000)),
        (DialectKind::Postgres, "+".repeat(300_000)),
        (DialectKind::Postgres, "COPY t FROM stdin;\n".repeat(30_000)),
        (
            DialectKind::Exasol,
            format!("CREATE SCRIPT s AS\n{}", "\n".repeat(300_000)),
        ),
    ];
    for (dialect, text) in texts {
        let started = std::time::Instant::now();
        assert_eq!(check(dialect, &text, &text), Ok(()));
        assert!(started.elapsed().as_secs() < 20, "{dialect:?}");
    }
}

#[test]
fn text_of_any_kind_equals_itself() {
    let pieces = [
        "'", "\"", "`", "$$", "/*", "*/", "--", "#", "\n", "\r\n", "\\", "[", "]", "{{", "}}", ";",
        "é", "SET ", "=", "COPY ", "FROM ", "stdin", "q'[", "1.", ".5", "@", ":", "%(", "GO", "<",
        ">", "\u{feff}", "array", " ",
    ];
    let mut seed = 1_u64;
    for _ in 0..400 {
        let mut text = String::new();
        for _ in 0..24 {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963);
            let place = usize::try_from(seed >> 40).unwrap() % pieces.len();
            text.push_str(pieces[place]);
        }
        for dialect in [
            DialectKind::Ansi,
            DialectKind::Postgres,
            DialectKind::Mysql,
            DialectKind::Oracle,
            DialectKind::Tsql,
            DialectKind::Bigquery,
            DialectKind::Snowflake,
            DialectKind::Hive,
            DialectKind::Exasol,
        ] {
            assert_eq!(check(dialect, &text, &text), Ok(()), "{text:?}");
        }
    }
}

#[test]
fn a_rule_changes_only_its_own_operators() {
    let config = config(DialectKind::Postgres);
    let allowed = Allowed {
        dialect: config.get_dialect(),
        case: Case::Keywords,
        placeholders: false,
        keywords: None,
    };
    for (code, before, after, kept) in [
        ("ST08", "(a && b)", "a && b", true),
        ("ST08", "(a && b)", "a & & b", false),
        ("ST08", "(a != b)", "a ! = b", false),
        ("ST09", "a < b", "b > a", true),
        ("ST09", "a &< b", "b &> a", false),
        ("CV01", "a != b", "a <> b", true),
        ("CV01", "a != b", "a = b", false),
        ("AL01", "a != b", "a <> b", false),
        ("CV11", "a::int", "CAST(a AS int)", true),
        ("CV11", "a->b::int", "CAST(a - b AS int)", false),
        ("CV04", "count(1)", "count(*)", true),
    ] {
        let result = keeps_operators(code, before, after, &allowed);
        assert_eq!(result.is_ok(), kept, "{code}: {before} -> {after}");
    }
}
