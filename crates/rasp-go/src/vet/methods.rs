use std::borrow::Cow;

use crate::ast::{Decl, Expr, FieldList, FuncType, Ident};
use crate::walk::{Visitor, walk_file};

use super::Report;
use super::names::Names;

const NAME: &str = "stdmethods";
const UNCERTAIN_NAMES: [&str; 7] = [
    "Decoder",
    "Encoder",
    "Reader",
    "ScanState",
    "StartElement",
    "State",
    "Writer",
];

struct Signature {
    params: &'static [&'static str],
    results: &'static [&'static str],
    marker: bool,
}

const fn signature(
    params: &'static [&'static str],
    results: &'static [&'static str],
    marker: bool,
) -> Option<Signature> {
    Some(Signature {
        params,
        results,
        marker,
    })
}

fn expected(name: &str) -> Option<Signature> {
    match name {
        "As" => signature(&["any"], &["bool"], false),
        "Format" => signature(&["fmt.State", "rune"], &[], true),
        "GobDecode" | "UnmarshalJSON" => signature(&["[]byte"], &["error"], false),
        "GobEncode" | "MarshalJSON" => signature(&[], &["[]byte", "error"], false),
        "Is" => signature(&["error"], &["bool"], false),
        "MarshalXML" => signature(&["*xml.Encoder", "xml.StartElement"], &["error"], false),
        "ReadByte" => signature(&[], &["byte", "error"], false),
        "ReadFrom" => signature(&["io.Reader"], &["int64", "error"], true),
        "ReadRune" => signature(&[], &["rune", "int", "error"], false),
        "Scan" => signature(&["fmt.ScanState", "rune"], &["error"], true),
        "Seek" => signature(&["int64", "int"], &["int64", "error"], true),
        "UnmarshalXML" => signature(&["*xml.Decoder", "xml.StartElement"], &["error"], false),
        "UnreadByte" | "UnreadRune" => signature(&[], &["error"], false),
        "WriteByte" => signature(&["byte"], &["error"], false),
        "WriteTo" => signature(&["io.Writer"], &["int64", "error"], true),
        _ => None,
    }
}

struct Actual<'s> {
    name: &'s str,
    typ: String,
    is_certain: bool,
}

struct Methods<'r, 'a, 'p, 's> {
    names: &'r Names<'a, 'p, 's>,
    report: &'r mut Report<'a, 's>,
}

fn agrees(expected: &str, actual: &Actual<'_>) -> bool {
    actual.typ == expected || expected == "any" && actual.typ == "interface{}"
}

fn disagrees(expected: &[&str], actual: &[Actual<'_>]) -> bool {
    expected.len() != actual.len()
        || expected
            .iter()
            .zip(actual)
            .any(|(expected, actual)| actual.is_certain && !agrees(expected, actual))
}

fn listed(types: &[&str]) -> String {
    types.join(", ")
}

fn listed_actual(actual: &[Actual<'_>]) -> String {
    let actual: Vec<_> = actual
        .iter()
        .map(|actual| match actual.name {
            "" => Cow::Borrowed(&*actual.typ),
            name => Cow::Owned(format!("{name} {}", actual.typ)),
        })
        .collect();
    actual.join(", ")
}

fn with_results(results: &str, needs_parens: bool) -> String {
    match results {
        "" => String::new(),
        results if needs_parens => format!(" ({results})"),
        results => format!(" {results}"),
    }
}

impl<'s> Methods<'_, '_, '_, 's> {
    fn type_name(&self, typ: &Expr<'s>) -> (String, bool) {
        let nested = |prefix: &str, typ: &Expr<'s>| {
            let (name, is_certain) = self.type_name(typ);
            (format!("{prefix}{name}"), is_certain)
        };
        match typ {
            Expr::Ident(ident) => match self.names.kind(ident) {
                Some(_) if self.names.is_local(ident) => (ident.name.to_owned(), true),
                Some(_) => (
                    format!("{}.{}", self.report.source.package(), ident.name),
                    true,
                ),
                None => (ident.name.to_owned(), self.names.is_predeclared(ident)),
            },
            Expr::Selector(selector) => {
                let name = selector.sel.name;
                let path = selector.x.as_ident().and_then(|x| self.names.import(x));
                let path = path.unwrap_or_default();
                let package = path.rsplit('/').next().unwrap_or(path);
                let is_certain = matches!(path, "encoding/xml" | "fmt" | "io")
                    || !UNCERTAIN_NAMES.contains(&name);
                (format!("{package}.{name}"), is_certain)
            }
            Expr::Paren(paren) => self.type_name(&paren.x),
            Expr::Star(star) => nested("*", &star.x),
            Expr::Array(array) if array.len.is_none() => nested("[]", &array.elt),
            Expr::Ellipsis(ellipsis) => ellipsis
                .elt
                .as_ref()
                .map_or_else(Default::default, |elt| nested("[]", elt)),
            Expr::Interface(interface) if interface.methods.list.is_empty() => {
                ("interface{}".to_owned(), true)
            }
            _ => (self.report.print(typ), true),
        }
    }

    fn actual(&self, fields: Option<&FieldList<'s>>) -> Vec<Actual<'s>> {
        let mut actual = Vec::new();
        for field in fields.into_iter().flat_map(|fields| fields.list.iter()) {
            let (typ, is_certain) = self.type_name(&field.typ);
            let names = field.names.iter().filter_map(Expr::as_ident);
            let unnamed = field.names.is_empty().then_some("");
            for name in names.map(|name| name.name).chain(unnamed) {
                actual.push(Actual {
                    name,
                    typ: typ.clone(),
                    is_certain,
                });
            }
        }
        actual
    }

    fn method(&mut self, ident: &Ident<'s>, typ: &FuncType<'s>, is_error: impl FnOnce() -> bool) {
        let name = ident.name;
        if name == "Unwrap" {
            let is_valid = |results: &[Actual<'_>]| match results {
                [result] => !result.is_certain || matches!(&*result.typ, "error" | "[]error"),
                _ => false,
            };
            let results = self.actual(typ.results.as_ref());
            if (typ.params.count() > 0 || !is_valid(&results)) && is_error() {
                let message =
                    "method Unwrap() should have signature Unwrap() error or Unwrap() []error";
                self.report.add(NAME, ident.pos, message);
            }
            return;
        }
        let Some(expected) = expected(name) else {
            return;
        };
        let params = self.actual(Some(&typ.params));
        let results = self.actual(typ.results.as_ref());
        if name == "WriteTo" && params.len() > 1 {
            return;
        }
        let is_marked = || {
            params
                .first()
                .is_some_and(|first| first.is_certain && agrees(expected.params[0], first))
        };
        if expected.marker && !is_marked()
            || !(disagrees(expected.params, &params) || disagrees(expected.results, &results))
            || matches!(name, "Is" | "As") && !is_error()
        {
            return;
        }
        let has_named_result = results
            .first()
            .is_some_and(|result| !result.name.is_empty());
        let message = format!(
            "method {name}({}){} should have signature {name}({}){}",
            listed_actual(&params),
            with_results(
                &listed_actual(&results),
                results.len() > 1 || has_named_result
            ),
            listed(expected.params),
            with_results(&listed(expected.results), expected.results.len() > 1),
        );
        self.report.add(NAME, ident.pos, message);
    }

    fn is_error_interface(&self, methods: &FieldList<'s>) -> bool {
        methods.list.iter().any(|field| match &*field.names {
            [] => matches!(&field.typ, Expr::Ident(ident)
                if ident.name == "error" && self.names.is_predeclared(ident)),
            [name] => {
                name.as_ident().is_some_and(|name| name.name == "Error")
                    && matches!(&field.typ, Expr::Func(typ) if returns_string(typ))
            }
            _ => false,
        })
    }
}

pub(super) fn returns_string(typ: &FuncType<'_>) -> bool {
    typ.params.count() == 0
        && typ.results.as_ref().is_some_and(|results| {
            results.count() == 1
                && matches!(&results.list[0].typ, Expr::Ident(typ) if typ.name == "string")
        })
}

impl<'e, 's: 'e> Visitor<'e, 's> for Methods<'_, '_, '_, 's> {
    fn expr(&mut self, expr: &'e Expr<'s>) -> bool {
        if let Expr::Interface(interface) = expr {
            let is_error = self.is_error_interface(&interface.methods);
            for field in interface.methods.list.iter() {
                if let Expr::Func(typ) = &field.typ {
                    for name in field.names.iter().filter_map(Expr::as_ident) {
                        self.method(name, typ, || is_error);
                    }
                }
            }
        }
        true
    }
}

pub(super) fn check<'a, 's>(names: &Names<'a, '_, 's>, report: &mut Report<'a, 's>) {
    let source = report.source;
    let mut methods = Methods { names, report };
    for decl in &source.file.decls {
        if let Decl::Func(decl) = decl
            && let Some(recv) = &decl.recv
            && let Some(name) = decl.name.as_ident()
        {
            methods.method(name, &decl.typ, || names.is_error_receiver(recv));
        }
    }
    walk_file(&mut methods, &source.file);
}
