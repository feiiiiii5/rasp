use sqruff_lib_core::dialects::init::DialectKind;

use super::lexer::{Kind, Lexer, Syntax, Token};

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Unit {
    Letter(char),
    Escaped(char),
    Doubled(char),
}

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Value {
    prefix: String,
    units: Vec<Unit>,
}

const fn has_double_quoted_strings(dialect: DialectKind) -> bool {
    matches!(
        dialect,
        DialectKind::Bigquery
            | DialectKind::Databricks
            | DialectKind::Doris
            | DialectKind::Hive
            | DialectKind::Impala
            | DialectKind::Mariadb
            | DialectKind::Mysql
            | DialectKind::Sparksql
            | DialectKind::Starrocks
    )
}

const fn doubles_quotes(dialect: DialectKind) -> bool {
    !matches!(
        dialect,
        DialectKind::Bigquery
            | DialectKind::Databricks
            | DialectKind::Hive
            | DialectKind::Impala
            | DialectKind::Sparksql
    )
}

pub(super) fn value(token: &Token<'_>, syntax: Syntax) -> Option<Value> {
    if token.kind != Kind::Quoted {
        return None;
    }
    let dialect = syntax.dialect();
    let (prefix, quote, rest) = match token.text.find(['\'', '"']) {
        Some(open)
            if !token
                .text
                .starts_with(['`', '[', '$', ':', '@', '{', '&', '%']) =>
        {
            let (prefix, rest) = token.text.split_at(open);
            (prefix, rest.chars().next()?, rest)
        }
        _ => {
            return token.text.starts_with('$').then(|| Value {
                prefix: token.text.to_owned(),
                units: Vec::new(),
            });
        }
    };
    if quote == '"' && !has_double_quoted_strings(dialect) {
        return None;
    }
    let prefix = prefix.to_ascii_lowercase();
    let quotes = if dialect == DialectKind::Bigquery
        && rest.len() >= 6
        && rest.starts_with(&quote.to_string().repeat(3))
    {
        3
    } else {
        1
    };
    let Some(inner) = rest
        .get(quotes..rest.len().saturating_sub(quotes))
        .filter(|_| token.complete)
    else {
        return Some(Value {
            prefix: token.text.to_owned(),
            units: Vec::new(),
        });
    };
    let escapes = syntax.escapes_after(&prefix);
    let raw = prefix.contains('r');
    let mut units = Vec::with_capacity(inner.len());
    let mut letters = inner.chars().peekable();
    while let Some(letter) = letters.next() {
        let unit = match letter {
            '\\' if raw => {
                units.push(Unit::Letter('\\'));
                match letters.next() {
                    Some(next) => Unit::Letter(next),
                    None => break,
                }
            }
            '\\' if escapes => match letters.next() {
                Some(next @ ('\\' | '\'' | '"' | '`')) => Unit::Letter(next),
                Some(next) => Unit::Escaped(next),
                None => Unit::Letter('\\'),
            },
            _ if letter == quote && quotes == 1 && letters.next_if_eq(&quote).is_some() => {
                if doubles_quotes(dialect) {
                    Unit::Letter(quote)
                } else {
                    Unit::Doubled(quote)
                }
            }
            _ => Unit::Letter(letter),
        };
        units.push(unit);
    }
    Some(Value { prefix, units })
}

pub(super) struct Kept {
    strings: Vec<Value>,
    texts: Vec<String>,
}

impl Kept {
    pub(super) fn of<'a>(parts: impl Iterator<Item = &'a str>, syntax: Syntax) -> Self {
        let mut kept = Self {
            strings: Vec::new(),
            texts: Vec::new(),
        };
        for part in parts {
            for token in Lexer::new(part, syntax) {
                if matches!(token.kind, Kind::Comment | Kind::Raw) {
                    kept.texts.push(token.text.to_owned());
                }
                kept.strings.extend(value(&token, syntax));
            }
        }
        kept.strings.sort_unstable();
        kept
    }

    pub(super) fn equals(&self, after: &Self) -> bool {
        self.texts.is_empty() && after.texts.is_empty() && self.strings == after.strings
    }
}

#[cfg(test)]
mod tests {
    use sqruff_lib_core::dialects::init::DialectKind;

    use super::value;
    use crate::tools::sql::lexer::{Lexer, Syntax};

    fn same(dialect: DialectKind, before: &str, after: &str) -> bool {
        Syntax::readings(dialect, false).into_iter().all(|syntax| {
            let read = |text| {
                let mut tokens = Lexer::new(text, syntax);
                let token = tokens.next().unwrap();
                assert!(tokens.next().is_none(), "{text} is one token");
                value(&token, syntax)
            };
            let (before, after) = (read(before), read(after));
            before.is_some() && before == after
        })
    }

    #[test]
    fn a_literal_is_compared_by_its_value() {
        for (dialect, before, after) in [
            (DialectKind::Mysql, r"'a\\b'", r#""a\\b""#),
            (DialectKind::Mysql, r"'it\'s'", r#""it's""#),
            (DialectKind::Mysql, "'it''s'", r#""it's""#),
            (DialectKind::Mysql, r#"'say "x"'"#, r#""say \"x\"""#),
            (DialectKind::Mysql, r"'a\nb'", r#""a\nb""#),
            (DialectKind::Bigquery, r"r'a\b'", r#"R"a\b""#),
            (DialectKind::Bigquery, "'''a\nb'''", "\"\"\"a\nb\"\"\""),
            (DialectKind::Bigquery, r"'''it\'s'''", r#""it's""#),
            (DialectKind::Postgres, "'a'", "'a'"),
            (DialectKind::Postgres, "$$a$$", "$$a$$"),
            (DialectKind::Hive, "'é'", "\"é\""),
        ] {
            assert!(same(dialect, before, after), "{before} {after}");
        }
        for (dialect, before, after) in [
            (DialectKind::Mysql, r"'a\\b'", r#""a\b""#),
            (DialectKind::Mysql, r"'a\\'", "\"a\""),
            (DialectKind::Mysql, r"'a\%'", "\"a%\""),
            (DialectKind::Mysql, "'a'", "x'a'"),
            (DialectKind::Mysql, r#"'a"b'"#, "\"ab\""),
            (DialectKind::Mysql, "'a''b'", "\"ab\""),
            (DialectKind::Bigquery, r"r'a\\b'", r"'a\\b'"),
            (DialectKind::Bigquery, r"r'a\nb'", r"'a\nb'"),
            (DialectKind::Hive, "'a''b'", "\"a'b\""),
            (DialectKind::Clickhouse, "'Hello'", "\"Hello\""),
            (DialectKind::Postgres, "'a'", "\"a\""),
            (DialectKind::Postgres, r"'a\\b'", r"'a\b'"),
            (DialectKind::Postgres, "$$a$$", "$$b$$"),
            (DialectKind::Ansi, r"'a\\b'", r"'a\b'"),
        ] {
            assert!(!same(dialect, before, after), "{before} {after}");
        }
    }
}
