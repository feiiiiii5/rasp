use std::path::Path;

use super::{Rewritten, Setup, Use, line_ending};
use crate::tools::sql::config::Settings;
use sqruff_lib::core::config::Value;

fn setup(dialect: &str, rules: &str) -> std::sync::Arc<Setup> {
    let core = [("dialect", dialect), ("rules", rules)]
        .into_iter()
        .map(|(key, value)| (key.to_owned(), Value::String(value.into())))
        .collect();
    let settings = Settings::from([("core".to_owned(), Value::Map(core))]);
    Setup::of(settings, "", Use::Fix).unwrap()
}

fn written(dialect: &str, rules: &str, text: &str) -> String {
    match setup(dialect, rules).fix(Path::new("a.sql"), text).unwrap() {
        Rewritten::Text(fixed) => fixed,
        Rewritten::Unparsed(reason) => panic!("{text}: {reason}"),
        Rewritten::Refused(difference) => panic!("{text}: {difference}"),
    }
}

fn is_refused(dialect: &str, rules: &str, text: &str, damaged: &str) -> bool {
    let fixed = setup(dialect, rules).fix_with(Path::new("a.sql"), text, line_ending(text), |_| {
        damaged.to_owned()
    });
    matches!(fixed.unwrap(), Rewritten::Refused(_))
}

struct Tampered {
    dialect: &'static str,
    rules: &'static str,
    text: &'static str,
    fixed: &'static str,
    damaged: &'static [&'static str],
}

const TAMPERED: &[Tampered] = &[
    Tampered {
        dialect: "postgres",
        rules: "CV01",
        text: "select a <> 1 and b < 2, c != 3;\n",
        fixed: "select a <> 1 and b < 2, c <> 3;\n",
        damaged: &[
            "select a != 1 and b < 2, c <> 3;\n",
            "select a <> 1 and b > 2, c <> 3;\n",
            "select a <> 1 and b <> 2, c < 3;\n",
            "select a <> 1 and b < 2, c = 3;\n",
        ],
    },
    Tampered {
        dialect: "postgres",
        rules: "ST09",
        text: "select 1 from a left join b on b.x < a.y and a.z < b.z;\n",
        fixed: "select 1 from a left join b on a.y > b.x and a.z < b.z;\n",
        damaged: &[
            "select 1 from a left join b on b.x > a.y and a.z < b.z;\n",
            "select 1 from a left join b on a.y < b.x and a.z < b.z;\n",
            "select 1 from a left join b on a.y > b.x and b.z < a.z;\n",
            "select 1 from a left join b on a.x > b.y and a.z < b.z;\n",
        ],
    },
    Tampered {
        dialect: "postgres",
        rules: "AL01",
        text: "SELECT a FROM t b, u AS c;\n",
        fixed: "SELECT a FROM t AS b, u AS c;\n",
        damaged: &[
            "SELECT a AS FROM t b, u AS c;\n",
            "SELECT a FROM t b AS, u AS c;\n",
            "SELECT a FROM t AS b, u c;\n",
            "SELECT a FROM t AS b, u AS AS c;\n",
        ],
    },
    Tampered {
        dialect: "mysql",
        rules: "CV06",
        text: "select 1 -- c\n;\nselect 2;\n",
        fixed: "select 1; -- c\nselect 2;\n",
        damaged: &[
            "select 1 -- c\nselect 2;\n",
            "select 1;\nselect 2; -- c\n",
            "-- c\nselect 1;\nselect 2;\n",
        ],
    },
    Tampered {
        dialect: "bigquery",
        rules: "CV10",
        text: "select \"c\", 'a\\\\b';\n",
        fixed: "select \"c\", \"a\\\\b\";\n",
        damaged: &[
            "select \"c\", \"a\\b\";\n",
            "select 'c', \"a\\\\b\";\n",
            "select \"a\\\\b\", \"c\";\n",
        ],
    },
];

#[test]
fn a_change_is_allowed_only_at_the_place_of_its_fix() {
    for case in TAMPERED {
        let Tampered {
            dialect,
            rules,
            text,
            fixed,
            damaged,
        } = case;
        assert_eq!(written(dialect, rules, text), *fixed);
        for damaged in *damaged {
            assert!(is_refused(dialect, rules, text, damaged), "{damaged}");
        }
    }
}

#[test]
fn a_fix_that_noqa_turns_off_is_no_excuse() {
    let text = "SELECT a FROM t b; -- noqa: AL01\nSELECT a FROM t b;\n";
    let fixed = "SELECT a FROM t b; -- noqa: AL01\nSELECT a FROM t AS b;\n";
    assert_eq!(written("postgres", "AL01", text), fixed);
    let damaged = "SELECT a FROM t AS b; -- noqa: AL01\nSELECT a FROM t AS b;\n";
    assert!(is_refused("postgres", "AL01", text, damaged));
}

#[test]
fn line_ends_inside_strings_are_kept_beside_a_fix() {
    let text = "SELECT 'a\r\nb' FROM t b;\r\n";
    let fixed = "SELECT 'a\r\nb' FROM t AS b;\r\n";
    assert_eq!(written("postgres", "AL01", text), fixed);
    let damaged = "SELECT 'a\nb' FROM t AS b;\r\n";
    assert!(is_refused("postgres", "AL01", text, damaged));
}
