use crate::ast::{Decl, Expr, FieldList, FuncDecl};
use crate::comment_text::comment_text;

use super::Report;
use super::names::Package;

const NAME: &str = "tests";

fn starts_lowercase(text: &str) -> bool {
    text.chars().next().is_some_and(char::is_lowercase)
}

fn is_test_parameter(typ: &Expr<'_>, wanted: &str) -> bool {
    let Expr::Star(star) = typ else {
        return false;
    };
    match &star.x {
        Expr::Ident(name) => name.name == wanted,
        Expr::Selector(selector) => selector.sel.name == wanted,
        _ => false,
    }
}

fn has_fields(fields: Option<&FieldList<'_>>) -> bool {
    fields.is_some_and(|fields| !fields.list.is_empty())
}

fn is_output(text: &str) -> bool {
    let text = text
        .trim_start_matches(['\t', '\n', '\u{B}', '\u{C}', '\r', ' '])
        .to_ascii_lowercase();
    text.strip_prefix("unordered ")
        .unwrap_or(&text)
        .starts_with("output:")
}

struct Function<'a, 's> {
    decl: &'a FuncDecl<'s>,
    name: &'s str,
}

fn test(function: &Function<'_, '_>, prefix: &str, suffix: &str, report: &mut Report<'_, '_>) {
    let Function { decl, name } = function;
    let [param] = &*decl.typ.params.list else {
        return;
    };
    if has_fields(decl.typ.results.as_ref())
        || param.names.len() > 1
        || !is_test_parameter(&param.typ, &prefix[..1])
    {
        return;
    }
    if let Some(params) = &decl.typ.type_params
        && !params.list.is_empty()
    {
        let message = format!(
            "{name} has type parameters: it will not be run by go test as a {prefix}XXX function"
        );
        report.add(NAME, params.opening, message);
    }
    if starts_lowercase(suffix) {
        let message = format!(
            "{name} has malformed name: first letter after '{prefix}' must not be lowercase"
        );
        report.add(NAME, decl.name.pos(), message);
    }
}

fn example_name(
    function: &Function<'_, '_>,
    suffix: &str,
    package: &Package<'_, '_>,
    report: &mut Report<'_, '_>,
) {
    let Function { decl, name } = function;
    let pos = decl.typ.pos();
    let problems = [
        (has_fields(Some(&decl.typ.params)), "should be niladic"),
        (
            has_fields(decl.typ.results.as_ref()),
            "should return nothing",
        ),
        (
            has_fields(decl.typ.type_params.as_ref()),
            "should not have type params",
        ),
    ];
    for (_, problem) in problems.iter().filter(|(found, _)| *found) {
        report.add(NAME, pos, format!("{name} {problem}"));
    }
    if let [ident, member, ..] = &*suffix.splitn(3, '_').collect::<Vec<_>>()
        && !starts_lowercase(member)
        && package.lacks_member(ident, member)
    {
        let message = format!("{name} refers to unknown field or method: {ident}.{member}");
        report.add(NAME, pos, message);
    }
    let malformed = suffix
        .strip_prefix('_')
        .or_else(|| suffix.splitn(3, '_').nth(2));
    if let Some(malformed) = malformed
        && !starts_lowercase(malformed)
    {
        let message = format!("{name} has malformed example suffix: {malformed}");
        report.add(NAME, pos, message);
    }
}

fn example_output(function: &Function<'_, '_>, report: &mut Report<'_, '_>) {
    let (start, end) = (function.decl.typ.pos(), function.decl.end());
    let groups = &report.source.comments.groups;
    let first = groups.partition_point(|group| group.pos() < start);
    let comments: Vec<_> = groups[first..]
        .iter()
        .take_while(|group| group.end() <= end)
        .map(|group| (group.pos(), is_output(&comment_text(group))))
        .collect();
    let message = if comments.iter().filter(|(_, is_output)| *is_output).count() > 1 {
        "there can only be one output comment block per example"
    } else {
        "output comment block must be the last comment block"
    };
    if let Some((_, others)) = comments.split_last() {
        for (pos, _) in others.iter().filter(|(_, is_output)| *is_output) {
            report.add(NAME, *pos, message);
        }
    }
}

pub(super) fn check(package: &Package<'_, '_>, report: &mut Report<'_, '_>) {
    if !report.source.is_test() {
        return;
    }
    let source = report.source;
    for decl in &source.file.decls {
        let Decl::Func(decl) = decl else {
            continue;
        };
        let Some(name) = decl.name.as_ident() else {
            continue;
        };
        if decl.recv.is_some() {
            continue;
        }
        let function = Function {
            decl,
            name: name.name,
        };
        if let Some(suffix) = name.name.strip_prefix("Example") {
            example_name(&function, suffix, package, report);
            example_output(&function, report);
            continue;
        }
        for prefix in ["Test", "Benchmark", "Fuzz"] {
            if let Some(suffix) = name.name.strip_prefix(prefix) {
                test(&function, prefix, suffix, report);
            }
        }
    }
}
