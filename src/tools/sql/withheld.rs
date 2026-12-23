use hashbrown::HashMap;
use sqruff_lib::core::rules::LintResult;
use sqruff_lib::core::rules::context::RuleContext;
use sqruff_lib_core::dialects::init::DialectKind;
use sqruff_lib_core::dialects::syntax::{SyntaxKind, SyntaxSet};
use sqruff_lib_core::lint_fix::LintFix;
use sqruff_lib_core::parser::segments::ErasedSegment;

use super::guard::TYPES;
use super::lexer::{NESTED_TYPES, joins_operators};

const KEEP_RESULTS: &[&str] = &[
    "AL01", "AL02", "AL05", "AL09", "AM02", "AM03", "AM05", "CP01", "CP02", "CP03", "CP04", "CP05",
    "CV01", "CV02", "CV03", "CV04", "CV06", "CV07", "CV10", "CV11", "JJ01", "ST01", "ST08", "ST09",
    "ST12", "TQ03", "TQ04",
];

const BIGQUERY_FUNCTIONS: &[&str] = &[
    "ABS",
    "ANY_VALUE",
    "APPROX_COUNT_DISTINCT",
    "ARRAY_AGG",
    "ARRAY_CONCAT",
    "ARRAY_LENGTH",
    "ARRAY_TO_STRING",
    "AVG",
    "CAST",
    "CEIL",
    "COALESCE",
    "CONCAT",
    "COUNT",
    "COUNTIF",
    "CURRENT_DATE",
    "CURRENT_DATETIME",
    "CURRENT_TIMESTAMP",
    "DATE",
    "DATETIME",
    "DATE_ADD",
    "DATE_DIFF",
    "DATE_SUB",
    "DATE_TRUNC",
    "DENSE_RANK",
    "ENDS_WITH",
    "EXTRACT",
    "FIRST_VALUE",
    "FLOOR",
    "FORMAT",
    "FORMAT_DATE",
    "FORMAT_TIMESTAMP",
    "GENERATE_ARRAY",
    "GENERATE_DATE_ARRAY",
    "GENERATE_UUID",
    "GREATEST",
    "IF",
    "IFNULL",
    "JSON_EXTRACT",
    "JSON_EXTRACT_SCALAR",
    "JSON_QUERY",
    "JSON_VALUE",
    "LAG",
    "LAST_VALUE",
    "LEAD",
    "LEAST",
    "LENGTH",
    "LOGICAL_AND",
    "LOGICAL_OR",
    "LOWER",
    "MAX",
    "MIN",
    "MOD",
    "NTILE",
    "NULLIF",
    "PARSE_DATE",
    "PARSE_JSON",
    "PARSE_TIMESTAMP",
    "PERCENTILE_CONT",
    "RANK",
    "REGEXP_CONTAINS",
    "REGEXP_EXTRACT",
    "REGEXP_REPLACE",
    "REPLACE",
    "ROUND",
    "ROW_NUMBER",
    "SAFE_CAST",
    "SAFE_DIVIDE",
    "SPLIT",
    "STARTS_WITH",
    "STDDEV",
    "STRING_AGG",
    "STRPOS",
    "STRUCT",
    "SUBSTR",
    "SUM",
    "TIMESTAMP",
    "TIMESTAMP_ADD",
    "TIMESTAMP_DIFF",
    "TIMESTAMP_MILLIS",
    "TIMESTAMP_SUB",
    "TIMESTAMP_TRUNC",
    "TO_JSON_STRING",
    "TRIM",
    "UNNEST",
    "UPPER",
];

pub(super) const fn folds_names(dialect: DialectKind) -> bool {
    matches!(
        dialect,
        DialectKind::Postgres
            | DialectKind::Greenplum
            | DialectKind::Materialize
            | DialectKind::Oracle
            | DialectKind::Snowflake
            | DialectKind::Db2
            | DialectKind::Exasol
            | DialectKind::Hive
            | DialectKind::Impala
    )
}

pub(super) fn never_changes_case(code: &str, dialect: DialectKind) -> bool {
    match code {
        "CP02" => !folds_names(dialect),
        "CP03" | "CP05" => dialect == DialectKind::Clickhouse,
        _ => false,
    }
}

pub(super) fn can_fix(code: &str) -> bool {
    code.starts_with("LT") || KEEP_RESULTS.contains(&code)
}

const AFTER_A_TABLE: &[&str] = &[
    "anti",
    "any",
    "array",
    "asof",
    "final",
    "global",
    "sample",
    "semi",
    "tablesample",
];

const BEFORE_A_VALUE: &[&str] = &[
    "binary",
    "connect_by_root",
    "distinctrow",
    "high_priority",
    "prior",
    "stream",
    "straight_join",
    "try",
    "unique",
];

fn among(text: &str, words: &[&str]) -> bool {
    words.iter().any(|word| text.eq_ignore_ascii_case(word))
}

fn follows_a_kind_of_join(context: &RuleContext<'_>) -> bool {
    context.parent_stack.last().is_some_and(|tables| {
        tables
            .recursive_crawl(
                &SyntaxSet::single(SyntaxKind::AliasExpression),
                true,
                &SyntaxSet::EMPTY,
                false,
            )
            .iter()
            .any(|alias| among(alias.raw().trim(), AFTER_A_TABLE))
    })
}

fn opens_a_query(results: &[LintResult]) -> bool {
    let mut fixes = results.iter().flat_map(|result| &result.fixes);
    fixes.all(|fix| {
        let LintFix::Replace { anchor, .. } = fix else {
            return true;
        };
        let code = anchor.get_raw_segments();
        let mut words = code
            .iter()
            .filter(|part| part.is_code() && !matches!(part.raw().as_str(), "" | "("));
        words
            .next()
            .is_some_and(|word| among(word.raw(), &["select", "with", "values", "from", "table"]))
    })
}

fn is_no_plain_cast(fix: &LintFix) -> bool {
    let text = fix.anchor().raw().to_lowercase();
    let mut words = text.split_whitespace();
    text.contains("::")
        && (text.starts_with(['-', '+'])
            || words.any(|word| word == "zone")
            || text.ends_with("interval"))
}

pub(super) fn withhold(
    code: &str,
    results: &mut [LintResult],
    context: &RuleContext<'_>,
    words: &mut WordsOfStatement,
) {
    if results.iter().all(|result| result.fixes.is_empty()) {
        return;
    }
    let dialect = context.dialect.name();
    let segment = &context.segment;
    let raw = segment.raw();
    let all = !can_fix(code)
        || never_changes_case(code, dialect)
        || match code {
            "AL01" => removes_text(results) || among(raw, AFTER_A_TABLE),
            "AL02" => {
                raw.starts_with(['\'', '"'])
                    || removes_text(results)
                    || context.parent_stack.last().is_some_and(|element| {
                        let word = element.raw().split_whitespace().next();
                        word.is_some_and(|word| among(word, BEFORE_A_VALUE))
                    })
            }
            "AL05" => dialect == DialectKind::Clickhouse || has_a_hint(context),
            "AL09" => !folds_names(dialect) || names_its_output(context, words),
            "CP01" => {
                raw.eq_ignore_ascii_case("prior")
                    && !(folds_names(dialect) || dialect == DialectKind::Redshift)
            }
            "CP02" => {
                !raw.is_ascii()
                    || segment.is_type(SyntaxKind::PropertiesNakedIdentifier)
                    || (dialect == DialectKind::Oracle && is_deep_reference(context))
            }
            "CP03" => {
                names_a_function_of_the_user(context)
                    || (dialect == DialectKind::Bigquery
                        && !BIGQUERY_FUNCTIONS.contains(&raw.to_uppercase().as_str()))
            }
            "CP05" => raw.contains('[') && dialect == DialectKind::Tsql || !is_known_type(raw),
            "AM02" => !has_union_distinct(dialect),
            "AM05" => dialect == DialectKind::Clickhouse || follows_a_kind_of_join(context),
            "CV02" => dialect == DialectKind::Oracle || !is_in_a_query(context),
            "CV10" => {
                !always_quotes_strings_twice(dialect)
                    || context.parent_stack.iter().any(|parent| {
                        parent.is_type(SyntaxKind::AddFileStatement)
                            || parent.is_type(SyntaxKind::AddJarStatement)
                    })
            }
            "CV11" => {
                dialect == DialectKind::Clickhouse
                    || is_subscripted(context)
                    || turns_around(results)
                    || results
                        .iter()
                        .flat_map(|result| &result.fixes)
                        .any(is_no_plain_cast)
                    || (writes(results, "::") && !has_short_casts(dialect))
            }
            "ST01" => {
                raw.contains(';')
                    || segment
                        .get_raw_segments()
                        .iter()
                        .any(ErasedSegment::is_comment)
            }
            "ST08" => is_a_row_or_a_query(segment),
            "ST09" => raw.contains("&<") || raw.contains("&>"),
            "CV01" => joins_operators(dialect) && touches_an_operator(context),
            "CV07" => !opens_a_query(results),
            _ => false,
        };
    if all {
        for result in results.iter_mut() {
            result.fixes.clear();
        }
        return;
    }
    if code == "CV07" {
        let mut code = segment.get_raw_segments();
        code.retain(ErasedSegment::is_code);
        for result in results.iter_mut() {
            if !is_a_whole_statement(result, &code) {
                result.fixes.clear();
            }
        }
    }
    if code == "AL05" {
        let elements = segment.recursive_crawl(
            &SyntaxSet::single(SyntaxKind::FromExpressionElement),
            true,
            &SyntaxSet::EMPTY,
            false,
        );
        let output = names_its_output(context, words);
        let words = words.of(context);
        for result in results.iter_mut() {
            let needed = output
                    || result.fixes.iter().any(|fix| among(fix.anchor().raw().trim(), AFTER_A_TABLE))
                    || result.fixes.iter().any(|fix| {
                        matches!(fix, LintFix::Delete { anchor } if follows_a_line_comment(anchor, segment) || is_alias_needed(anchor, &elements, words))
                    });
            if needed {
                result.fixes.clear();
            }
        }
    }
}

#[derive(Debug, Default)]
pub(super) struct WordsOfStatement(Option<(u32, HashMap<String, usize>)>);

impl WordsOfStatement {
    fn of(&mut self, context: &RuleContext<'_>) -> &HashMap<String, usize> {
        let statement = context
            .parent_stack
            .iter()
            .find(|parent| parent.is_type(SyntaxKind::Statement))
            .or_else(|| context.parent_stack.first())
            .unwrap_or(&context.segment);
        let known = match self.0.take() {
            Some(known) if known.0 == statement.id() => known,
            _ => (statement.id(), words_of(statement)),
        };
        &self.0.insert(known).1
    }
}

fn words_of(statement: &ErasedSegment) -> HashMap<String, usize> {
    let mut words: HashMap<String, usize> = HashMap::new();
    for token in statement.get_raw_segments() {
        let is_word = |letter: char| letter.is_alphanumeric() || letter == '_';
        for word in token.raw().split(|letter| !is_word(letter)) {
            if !word.is_empty() {
                *words.entry(word.to_uppercase()).or_default() += 1;
            }
        }
    }
    words
}

fn names_its_output(context: &RuleContext<'_>, words: &mut WordsOfStatement) -> bool {
    let words = words.of(context);
    words.contains_key("FOR") && (words.contains_key("XML") || words.contains_key("JSON"))
}

fn is_alias_needed(
    alias: &ErasedSegment,
    elements: &[ErasedSegment],
    words: &HashMap<String, usize>,
) -> bool {
    let is_word = |letter: char| letter.is_alphanumeric() || letter == '_';
    let is_repeated = |name: &str| {
        name.split(|letter| !is_word(letter))
            .filter(|word| !word.is_empty() && !word.eq_ignore_ascii_case("as"))
            .any(|word| {
                words
                    .get(&word.to_uppercase())
                    .is_none_or(|count| *count > 1)
            })
    };
    let is_in = |element: &&ErasedSegment| {
        let mut parts = element.segments().iter();
        parts.any(|part| part.id() == alias.id())
    };
    let hides_a_name = |element: &ErasedSegment| {
        let source = element
            .segments()
            .iter()
            .find(|part| part.is_type(SyntaxKind::TableExpression));
        let repeated = source.is_none_or(|table| {
            let raw = table.raw();
            is_repeated(raw.rsplit('.').next().unwrap_or(raw))
        });
        repeated || element.raw().contains('(')
    };
    is_repeated(alias.raw())
        || is_join_word(alias)
        || elements.iter().filter(is_in).any(hides_a_name)
}

const JOIN_WORDS: &[&str] = &[
    "ALL",
    "ANTI",
    "ANY",
    "ASOF",
    "GLOBAL",
    "LOCAL",
    "PASTE",
    "POSITIONAL",
    "SEMI",
];

pub(super) fn is_join_word(alias: &ErasedSegment) -> bool {
    alias.is_type(SyntaxKind::AliasExpression)
        && JOIN_WORDS
            .iter()
            .any(|word| alias.raw().trim().eq_ignore_ascii_case(word))
}

fn is_deep_reference(context: &RuleContext<'_>) -> bool {
    context
        .parent_stack
        .last()
        .is_some_and(|parent| parent.raw().matches('.').count() > 1)
}

fn is_a_whole_statement(result: &LintResult, code: &[ErasedSegment]) -> bool {
    let Some(anchor) = &result.anchor else {
        return false;
    };
    let inner = anchor.get_raw_segments();
    let mut inner = inner.iter().filter(|raw| raw.is_code());
    let Some(first) = inner.next() else {
        return false;
    };
    let last = inner.next_back().unwrap_or(first);
    let place = |segment: &ErasedSegment| code.iter().position(|raw| raw.id() == segment.id());
    let is_end = |raw: Option<&ErasedSegment>| raw.is_none_or(|raw| raw.raw() == ";");
    place(first).zip(place(last)).is_some_and(|(first, last)| {
        is_end(first.checked_sub(1).and_then(|before| code.get(before)))
            && is_end(code.get(last + 1))
    })
}

fn is_known_type(raw: &str) -> bool {
    raw.split(|letter: char| !(letter.is_alphanumeric() || letter == '_'))
        .filter(|word| !word.is_empty() && !word.bytes().all(|byte| byte.is_ascii_digit()))
        .all(|word| {
            TYPES
                .iter()
                .chain(NESTED_TYPES)
                .any(|name| word.eq_ignore_ascii_case(name))
        })
}

fn next_code<'a>(context: &'a RuleContext<'_>) -> Option<&'a ErasedSegment> {
    context.parent_stack.last().and_then(|parent| {
        parent
            .segments()
            .iter()
            .skip_while(|part| part.id() != context.segment.id())
            .skip(1)
            .find(|part| !part.is_meta() && !part.raw().trim().is_empty())
    })
}

pub(super) fn is_called(context: &RuleContext<'_>) -> bool {
    next_code(context).is_some_and(|part| part.raw().starts_with('('))
}

fn turns_around(results: &[LintResult]) -> bool {
    let is_convert = |part: &ErasedSegment| {
        part.get_raw_segments()
            .iter()
            .find(|token| !token.raw().is_empty())
            .is_some_and(|token| token.raw().eq_ignore_ascii_case("convert"))
    };
    results
        .iter()
        .flat_map(|result| &result.fixes)
        .any(|fix| match fix {
            LintFix::Replace { anchor, edit, .. } => {
                is_convert(anchor) || edit.iter().any(is_convert)
            }
            _ => false,
        })
}

fn names_a_function_of_the_user(context: &RuleContext<'_>) -> bool {
    let mut parents = context.parent_stack.iter().rev();
    let is_named = parents
        .next()
        .is_some_and(|parent| parent.is_type(SyntaxKind::FunctionName));
    let is_called = parents
        .next()
        .is_some_and(|parent| parent.is_type(SyntaxKind::Function));
    is_named
        && (!is_called
            || (context.dialect.name() == DialectKind::Tsql
                && parents
                    .next()
                    .is_some_and(|parent| parent.is_type(SyntaxKind::TableExpression))))
}

fn follows_a_line_comment(alias: &ErasedSegment, clause: &ErasedSegment) -> bool {
    let tokens = clause.get_raw_segments();
    let first = alias.get_raw_segments();
    let Some(first) = first.first() else {
        return false;
    };
    tokens
        .iter()
        .rev()
        .skip_while(|token| token.id() != first.id())
        .skip(1)
        .find(|token| !token.raw().trim().is_empty())
        .is_some_and(|token| token.is_type(SyntaxKind::InlineComment))
}

fn is_subscripted(context: &RuleContext<'_>) -> bool {
    next_code(context).is_some_and(|part| part.raw().starts_with(['[', '.', ':']))
}

fn touches_an_operator(context: &RuleContext<'_>) -> bool {
    let Some(parent) = context.parent_stack.last() else {
        return false;
    };
    let parts = parent.segments();
    let place = parts
        .iter()
        .position(|part| part.id() == context.segment.id());
    let mut after = parts
        .iter()
        .skip(place.map_or(parts.len(), |place| place + 1));
    after
        .find(|part| !part.raw().is_empty())
        .is_some_and(|part| part.raw().starts_with(is_operator_letter))
}

fn is_operator_letter(letter: char) -> bool {
    "~!@#%^&|?+-*/<>=".contains(letter)
}

fn is_a_row_or_a_query(clause: &ErasedSegment) -> bool {
    let first = clause
        .segments()
        .iter()
        .find(|part| part.is_type(SyntaxKind::SelectClauseElement))
        .unwrap_or(clause);
    first.raw().contains(',')
        || first.get_raw_segments().iter().any(|token| {
            let raw = token.raw();
            raw.eq_ignore_ascii_case("select") || raw.eq_ignore_ascii_case("from")
        })
}

fn removes_text(results: &[LintResult]) -> bool {
    let mut fixes = results.iter().flat_map(|result| &result.fixes);
    fixes.any(|fix| matches!(fix, LintFix::Delete { .. }))
}

fn writes(results: &[LintResult], text: &str) -> bool {
    let mut fixes = results.iter().flat_map(|result| &result.fixes);
    fixes.any(|fix| match fix {
        LintFix::Replace { edit, .. }
        | LintFix::CreateBefore { edit, .. }
        | LintFix::CreateAfter { edit, .. } => edit.iter().any(|part| part.raw().contains(text)),
        LintFix::Delete { .. } => false,
    })
}

fn has_a_hint(context: &RuleContext<'_>) -> bool {
    context
        .parent_stack
        .first()
        .is_some_and(|root| root.raw().contains("/*+"))
}

const fn has_short_casts(dialect: DialectKind) -> bool {
    matches!(
        dialect,
        DialectKind::Databricks
            | DialectKind::Duckdb
            | DialectKind::Greenplum
            | DialectKind::Materialize
            | DialectKind::Postgres
            | DialectKind::Redshift
            | DialectKind::Snowflake
            | DialectKind::Vertica
    )
}

const fn always_quotes_strings_twice(dialect: DialectKind) -> bool {
    matches!(
        dialect,
        DialectKind::Bigquery | DialectKind::Hive | DialectKind::Impala
    )
}

const fn has_union_distinct(dialect: DialectKind) -> bool {
    matches!(
        dialect,
        DialectKind::Ansi
            | DialectKind::Athena
            | DialectKind::Bigquery
            | DialectKind::Clickhouse
            | DialectKind::Databricks
            | DialectKind::Doris
            | DialectKind::Hive
            | DialectKind::Impala
            | DialectKind::Mariadb
            | DialectKind::Mysql
            | DialectKind::Snowflake
            | DialectKind::Starrocks
            | DialectKind::Trino
            | DialectKind::Vertica
    )
}

fn is_in_a_query(context: &RuleContext<'_>) -> bool {
    context.parent_stack.iter().any(|parent| {
        parent.is_type(SyntaxKind::SelectStatement) || parent.is_type(SyntaxKind::Expression)
    })
}
