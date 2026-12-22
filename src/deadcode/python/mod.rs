mod declared;
mod deps;

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use anyhow::{Context as _, Result};
use rayon::prelude::*;
use regex::Regex;
use ruff_python_ast::token::TokenKind;
use ruff_python_ast::visitor::{self, Visitor};
use ruff_python_ast::{
    BoolOp, ElifElseClause, ExceptHandler, Expr, ExprContext, Number, Operator, Parameter,
    PatternKeyword, Stmt, UnaryOp,
};
use ruff_text_size::{Ranged, TextSize};

use super::PythonOptions;
use super::report::Finding;

const WHITELISTS: &[(&str, &str)] = &[
    (
        "argparse",
        include_str!("../../../data/vulture-whitelists/argparse_whitelist.py"),
    ),
    (
        "ast",
        include_str!("../../../data/vulture-whitelists/ast_whitelist.py"),
    ),
    (
        "collections",
        include_str!("../../../data/vulture-whitelists/collections_whitelist.py"),
    ),
    (
        "ctypes",
        include_str!("../../../data/vulture-whitelists/ctypes_whitelist.py"),
    ),
    (
        "enum",
        include_str!("../../../data/vulture-whitelists/enum_whitelist.py"),
    ),
    (
        "logging",
        include_str!("../../../data/vulture-whitelists/logging_whitelist.py"),
    ),
    (
        "pint",
        include_str!("../../../data/vulture-whitelists/pint_whitelist.py"),
    ),
    (
        "socketserver",
        include_str!("../../../data/vulture-whitelists/socketserver_whitelist.py"),
    ),
    (
        "ssl",
        include_str!("../../../data/vulture-whitelists/ssl_whitelist.py"),
    ),
    (
        "string",
        include_str!("../../../data/vulture-whitelists/string_whitelist.py"),
    ),
    (
        "sys",
        include_str!("../../../data/vulture-whitelists/sys_whitelist.py"),
    ),
    (
        "threading",
        include_str!("../../../data/vulture-whitelists/threading_whitelist.py"),
    ),
    (
        "unittest",
        include_str!("../../../data/vulture-whitelists/unittest_whitelist.py"),
    ),
];

const PYTEST_FUNCTIONS: &[&str] = &[
    "setup_module",
    "teardown_module",
    "setup_function",
    "teardown_function",
];
const PYTEST_METHODS: &[&str] = &[
    "setup_class",
    "teardown_class",
    "setup_method",
    "teardown_method",
];
const TYPES: &[&str] = &[
    "attribute",
    "class",
    "function",
    "import",
    "method",
    "property",
    "variable",
    "unreachable_code",
];

fn error_code(typ: &str) -> &'static str {
    match typ {
        "attribute" => "V101",
        "class" => "V102",
        "function" => "V103",
        "import" => "V104",
        "method" => "V105",
        "property" => "V106",
        "variable" => "V107",
        _ => "V201",
    }
}

pub(crate) fn fnmatch(pattern: &str, case: bool) -> Option<Regex> {
    let mut out = String::from(if case { "^" } else { "(?i)^" });
    let mut chars = pattern.chars();
    while let Some(c) = chars.next() {
        match c {
            '*' => out.push_str("(?s:.*)"),
            '?' => out.push_str("(?s:.)"),
            '[' => {
                let mut class = String::new();
                let mut closed = false;
                for next in chars.by_ref() {
                    if next == ']' && !class.is_empty() {
                        closed = true;
                        break;
                    }
                    class.push(next);
                }
                if closed {
                    let body = class
                        .strip_prefix('!')
                        .map_or_else(|| class.clone(), |rest| format!("^{rest}"));
                    out.push('[');
                    out.push_str(&body.replace('\\', "\\\\"));
                    out.push(']');
                } else {
                    out.push_str("\\[");
                    out.push_str(&regex::escape(&class));
                }
            }
            other => out.push_str(&regex::escape(&other.to_string())),
        }
    }
    out.push('$');
    Regex::new(&out).ok()
}

fn matches_any(name: &str, patterns: &[Regex]) -> bool {
    patterns.iter().any(|p| p.is_match(name))
}

#[derive(Debug, Clone)]
struct Item {
    name: String,
    typ: &'static str,
    file: usize,
    first: usize,
    last: usize,
    message: String,
    confidence: u8,
}

#[derive(Debug, Default)]
struct FileResult {
    items: Vec<Item>,
    used: BTreeSet<String>,
    imports: BTreeSet<String>,
}

struct Lines {
    starts: Vec<u32>,
}

impl Lines {
    fn new(source: &str) -> Self {
        let mut starts = vec![0];
        for (i, b) in source.bytes().enumerate() {
            if b == b'\n' {
                starts.push(u32::try_from(i + 1).unwrap_or(u32::MAX));
            }
        }
        Self { starts }
    }

    fn line(&self, offset: TextSize) -> usize {
        self.starts
            .partition_point(|s| *s <= offset.to_u32())
            .max(1)
    }
}

struct Scanner<'s> {
    file: usize,
    path: &'s Path,
    is_test: bool,
    is_init: bool,
    lines: Lines,
    noqa: HashMap<String, BTreeSet<usize>>,
    ignore_names: &'s [Regex],
    ignore_decorators: &'s [Regex],
    result: FileResult,
    no_fall_through: BTreeSet<usize>,
}

static PERCENT_NAME: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"%\((\w+)\)").ok());

fn noqa_lines(source: &str) -> HashMap<String, BTreeSet<usize>> {
    static NOQA: LazyLock<Option<Regex>> = LazyLock::new(|| {
        Regex::new(r"(?i)# noqa(?::\s?(?P<codes>([A-Z]+[0-9]+(?:[,\s]+)?)+))?").ok()
    });
    let mut map: HashMap<String, BTreeSet<usize>> = HashMap::new();
    let Some(regex) = &*NOQA else {
        return map;
    };
    for (index, line) in source.lines().enumerate() {
        if let Some(captures) = regex.captures(line) {
            let codes = captures.name("codes").map_or("all", |m| m.as_str());
            for code in codes.split(',') {
                let code = code.trim();
                let code = match code {
                    "F401" => "V104",
                    "F841" => "V107",
                    other => other,
                };
                _ = map.entry(code.to_owned()).or_default().insert(index + 1);
            }
        }
    }
    map
}

fn is_special(name: &str) -> bool {
    name.starts_with("__") && name.ends_with("__")
}

fn decorator_name(expr: &Expr) -> String {
    let mut node = match expr {
        Expr::Call(call) => call.func.as_ref(),
        other => other,
    };
    let mut parts = Vec::new();
    loop {
        match node {
            Expr::Attribute(attr) => {
                parts.push(attr.attr.as_str().to_owned());
                node = &attr.value;
            }
            Expr::Name(name) => {
                parts.push(name.id.as_str().to_owned());
                break;
            }
            _ => {
                parts.clear();
                break;
            }
        }
    }
    parts.reverse();
    format!("@{}", parts.join("."))
}

fn number_truth(number: &Number) -> bool {
    match number {
        Number::Int(int) => int.to_string() != "0",
        Number::Float(f) => *f != 0.0,
        Number::Complex { real, imag } => *real != 0.0 || *imag != 0.0,
    }
}

fn is_literal(expr: &Expr) -> bool {
    literal_truth(expr).is_some()
}

fn literal_truth(expr: &Expr) -> Option<bool> {
    match expr {
        Expr::StringLiteral(s) => Some(!s.value.to_str().is_empty()),
        Expr::BytesLiteral(b) => Some(b.value.bytes().next().is_some()),
        Expr::NumberLiteral(n) => Some(number_truth(&n.value)),
        Expr::BooleanLiteral(b) => Some(b.value),
        Expr::NoneLiteral(_) => Some(false),
        Expr::EllipsisLiteral(_) => Some(true),
        Expr::Tuple(t) => t.elts.iter().all(is_literal).then_some(!t.elts.is_empty()),
        Expr::List(l) => l.elts.iter().all(is_literal).then_some(!l.elts.is_empty()),
        Expr::Set(s) => s.elts.iter().all(is_literal).then_some(!s.elts.is_empty()),
        Expr::Dict(d) => d
            .items
            .iter()
            .all(|item| item.key.as_ref().is_some_and(is_literal) && is_literal(&item.value))
            .then_some(!d.items.is_empty()),
        Expr::UnaryOp(u) if matches!(u.op, UnaryOp::USub | UnaryOp::UAdd) => {
            match u.operand.as_ref() {
                Expr::NumberLiteral(n) => Some(number_truth(&n.value)),
                _ => None,
            }
        }
        Expr::BinOp(b) if matches!(b.op, Operator::Add | Operator::Sub) => {
            let complex = |e: &Expr| matches!(e, Expr::NumberLiteral(n) if matches!(n.value, Number::Complex { .. }));
            let number = |e: &Expr| {
                matches!(e, Expr::NumberLiteral(_))
                    || matches!(e, Expr::UnaryOp(u) if matches!(u.operand.as_ref(), Expr::NumberLiteral(_)))
            };
            (number(&b.left) && complex(&b.right)).then_some(true)
        }
        Expr::Call(c)
            if c.arguments.args.is_empty()
                && c.arguments.keywords.is_empty()
                && matches!(c.func.as_ref(), Expr::Name(n) if n.id.as_str() == "set") =>
        {
            Some(false)
        }
        _ => None,
    }
}

fn safe_eval(expr: &Expr, default: bool) -> bool {
    match expr {
        Expr::BoolOp(b) => {
            let results: Vec<bool> = b.values.iter().map(|v| safe_eval(v, default)).collect();
            match b.op {
                BoolOp::And => results.iter().all(|r| *r),
                BoolOp::Or => results.iter().any(|r| *r),
            }
        }
        Expr::UnaryOp(u) if u.op == UnaryOp::Not => !safe_eval(&u.operand, !default),
        other => literal_truth(other).unwrap_or(default),
    }
}

fn always_false(expr: &Expr) -> bool {
    !safe_eval(expr, true)
}

fn always_true(expr: &Expr) -> bool {
    safe_eval(expr, false)
}

const fn stmt_kind(stmt: &Stmt) -> &'static str {
    match stmt {
        Stmt::Return(_) => "return",
        Stmt::Raise(_) => "raise",
        Stmt::Break(_) => "break",
        Stmt::Continue(_) => "continue",
        Stmt::If(_) => "if",
        Stmt::While(_) => "while",
        Stmt::Try(_) => "try",
        _ => "stmt",
    }
}

fn key(stmt: &Stmt) -> usize {
    std::ptr::from_ref(stmt).addr()
}

fn body_has_break(stmts: &[Stmt]) -> bool {
    for stmt in stmts {
        match stmt {
            Stmt::Break(_) => return true,
            Stmt::If(s) => {
                if body_has_break(&s.body)
                    || s.elif_else_clauses.iter().any(|c| body_has_break(&c.body))
                {
                    return true;
                }
            }
            Stmt::With(s) => {
                if body_has_break(&s.body) {
                    return true;
                }
            }
            Stmt::Try(s) => {
                let handlers = s.handlers.iter().any(|h| match h {
                    ExceptHandler::ExceptHandler(h) => body_has_break(&h.body),
                });
                if body_has_break(&s.body)
                    || handlers
                    || body_has_break(&s.orelse)
                    || body_has_break(&s.finalbody)
                {
                    return true;
                }
            }
            Stmt::Match(s) if s.cases.iter().any(|c| body_has_break(&c.body)) => {
                return true;
            }
            _ => {}
        }
    }
    false
}

impl Scanner<'_> {
    fn first_line(&self, stmt: &Stmt) -> usize {
        let decorators = match stmt {
            Stmt::FunctionDef(f) => f.decorator_list.first(),
            Stmt::ClassDef(c) => c.decorator_list.first(),
            _ => None,
        };
        decorators.map_or_else(
            || self.lines.line(stmt.start()),
            |d| self.lines.line(d.start()),
        )
    }

    fn last_line<T: Ranged>(&self, node: &T) -> usize {
        self.lines.line(node.end())
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "mirrors vulture's define signature"
    )]
    fn define(
        &mut self,
        typ: &'static str,
        name: &str,
        first: usize,
        last: usize,
        message: Option<String>,
        confidence: u8,
        ignored: bool,
    ) {
        let code = error_code(typ);
        let noqa = self.noqa.get(code).is_some_and(|l| l.contains(&first))
            || self.noqa.get("all").is_some_and(|l| l.contains(&first));
        if ignored || matches_any(name, self.ignore_names) || noqa {
            return;
        }
        self.result.items.push(Item {
            name: name.to_owned(),
            typ,
            file: self.file,
            first,
            last,
            message: message.unwrap_or_else(|| format!("unused {typ} '{name}'")),
            confidence,
        });
    }

    fn define_variable(&mut self, name: &str, line: usize, confidence: u8) {
        let ignored = name == "object"
            || name == "self"
            || (name.starts_with('_') && !name.starts_with("__"))
            || is_special(name);
        self.define("variable", name, line, line, None, confidence, ignored);
    }

    fn report_unreachable(&mut self, name: &str, first: usize, last: usize, message: String) {
        self.define(
            "unreachable_code",
            name,
            first,
            last,
            Some(message),
            100,
            false,
        );
    }

    fn statements(&mut self, stmts: &[Stmt]) -> bool {
        for (index, stmt) in stmts.iter().enumerate() {
            if self.no_fall_through.contains(&key(stmt)) {
                if let (Some(next), Some(last)) = (stmts.get(index + 1), stmts.last()) {
                    let kind = stmt_kind(stmt);
                    let first = self.first_line(next);
                    let end = self.last_line(last);
                    self.report_unreachable(
                        kind,
                        first,
                        end,
                        format!("unreachable code after '{kind}'"),
                    );
                }
                return false;
            }
        }
        true
    }

    fn if_chain(
        &mut self,
        test: &Expr,
        body: &[Stmt],
        first: usize,
        end: usize,
        rest: &[ElifElseClause],
    ) -> bool {
        let nested = match rest.first() {
            Some(clause) if clause.test.is_some() => {
                let tail = rest.get(1..).unwrap_or_default();
                let clause_end = rest.last().map_or(end, |c| self.last_line(c));
                clause.test.as_ref().map(|t| {
                    self.if_chain(
                        t,
                        &clause.body,
                        self.lines.line(clause.start()),
                        clause_end,
                        tail,
                    )
                })
            }
            _ => None,
        };
        let has_else = !rest.is_empty();
        let else_bounds = rest.first().and_then(|clause| {
            if clause.test.is_some() {
                Some((
                    self.lines.line(clause.start()),
                    rest.last().map_or(end, |c| self.last_line(c)),
                ))
            } else {
                Some((
                    self.first_line(clause.body.first()?),
                    clause.body.last().map_or(end, |s| self.last_line(s)),
                ))
            }
        });
        let can_else = |this: &mut Self, condition_true: bool| -> bool {
            match (rest.first(), nested) {
                (None, _) => !condition_true,
                (Some(_), Some(ft)) => ft,
                (Some(clause), None) => this.statements(&clause.body),
            }
        };
        let (if_ft, else_ft) = if always_false(test) {
            let last = body.last().map_or(first, |s| self.last_line(s));
            self.report_unreachable("if", first, last, "unsatisfiable 'if' condition".to_owned());
            (true, can_else(self, false))
        } else if always_true(test) {
            let if_ft = self.statements(body);
            let else_ft = can_else(self, true);
            if has_else {
                if let Some((a, b)) = else_bounds {
                    self.report_unreachable("else", a, b, "unreachable 'else' block".to_owned());
                }
            } else {
                self.report_unreachable("if", first, end, "redundant if-condition".to_owned());
            }
            (if_ft, else_ft)
        } else {
            let if_ft = self.statements(body);
            (if_ft, can_else(self, false))
        };
        if_ft || else_ft
    }

    fn reachability(&mut self, stmt: &Stmt) {
        match stmt {
            Stmt::Break(_) | Stmt::Continue(_) | Stmt::Return(_) | Stmt::Raise(_) => {
                _ = self.no_fall_through.insert(key(stmt));
            }
            Stmt::FunctionDef(f) => {
                _ = self.statements(&f.body);
            }
            Stmt::With(w) => {
                _ = self.statements(&w.body);
            }
            Stmt::For(f) => {
                _ = self.statements(&f.body);
            }
            Stmt::While(w) => {
                if always_false(&w.test) {
                    let first = self.first_line(stmt);
                    let last = w.body.last().map_or(first, |s| self.last_line(s));
                    self.report_unreachable(
                        "while",
                        first,
                        last,
                        "unsatisfiable 'while' condition".to_owned(),
                    );
                } else if always_true(&w.test) {
                    if let (Some(a), Some(b)) = (w.orelse.first(), w.orelse.last()) {
                        let first = self.first_line(a);
                        let last = self.last_line(b);
                        self.report_unreachable(
                            "else",
                            first,
                            last,
                            "unreachable 'else' block".to_owned(),
                        );
                    }
                    if !body_has_break(&w.body) {
                        _ = self.no_fall_through.insert(key(stmt));
                    }
                }
                _ = self.statements(&w.body);
            }
            Stmt::If(s) => {
                let first = self.first_line(stmt);
                let end = self.last_line(stmt);
                if !self.if_chain(&s.test, &s.body, first, end, &s.elif_else_clauses) {
                    _ = self.no_fall_through.insert(key(stmt));
                }
            }
            Stmt::Try(t) if !t.is_star => {
                let try_ft = self.statements(&t.body);
                if !try_ft && let (Some(a), Some(b)) = (t.orelse.first(), t.orelse.last()) {
                    let first = self.first_line(a);
                    let last = self.last_line(b);
                    self.report_unreachable(
                        "else",
                        first,
                        last,
                        "unreachable 'else' block".to_owned(),
                    );
                }
                let mut any_except = false;
                for handler in &t.handlers {
                    let ExceptHandler::ExceptHandler(h) = handler;
                    if self.statements(&h.body) {
                        any_except = true;
                        break;
                    }
                }
                if !try_ft && !any_except {
                    _ = self.no_fall_through.insert(key(stmt));
                }
            }
            _ => {}
        }
    }

    fn type_comment(&mut self, comment: &str) {
        let Some(text) = comment
            .strip_prefix('#')
            .and_then(|text| text.trim_start().strip_prefix("type:"))
            .map(str::trim_start)
        else {
            return;
        };
        if text
            .strip_prefix("ignore")
            .is_some_and(|rest| !rest.starts_with(|c: char| c.is_ascii_alphanumeric()))
        {
            return;
        }
        let parts = match text.split_once("->") {
            Some((parameters, returned)) if parameters.starts_with('(') => {
                vec![format!("self{parameters}"), returned.to_owned()]
            }
            _ => vec![text.to_owned()],
        };
        for part in parts {
            if let Ok(parsed) = ruff_python_parser::parse_expression(part.trim()) {
                self.visit_expr(parsed.expr());
            }
        }
    }

    fn format_names(&mut self, text: &str) {
        static FIELD: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"\{([^{}!:]*)").ok());
        static BRACKETS: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"\[\w*\]").ok());
        static IDENTIFIER: LazyLock<Option<Regex>> =
            LazyLock::new(|| Regex::new("^[a-zA-Z_][a-zA-Z0-9_]*").ok());
        let (Some(field), Some(brackets), Some(ident)) = (&*FIELD, &*BRACKETS, &*IDENTIFIER) else {
            return;
        };
        let cleaned = text.replace("{{", "").replace("}}", "");
        for capture in field.captures_iter(&cleaned) {
            let Some(name) = capture.get(1).map(|m| m.as_str()) else {
                continue;
            };
            if name.is_empty() {
                continue;
            }
            for part in brackets.replace_all(name, "").split('.') {
                if ident.is_match(part) {
                    _ = self.result.used.insert(part.to_owned());
                }
            }
        }
    }
}

fn is_locals_call(expr: &Expr) -> bool {
    matches!(expr, Expr::Call(c) if c.arguments.args.is_empty() && c.arguments.keywords.is_empty() && matches!(c.func.as_ref(), Expr::Name(n) if n.id.as_str() == "locals"))
}

impl<'a> Visitor<'a> for Scanner<'_> {
    fn visit_stmt(&mut self, stmt: &'a Stmt) {
        visitor::walk_stmt(self, stmt);
        self.reachability(stmt);
        match stmt {
            Stmt::FunctionDef(f) => {
                let decorators: Vec<String> = f
                    .decorator_list
                    .iter()
                    .map(|d| decorator_name(&d.expression))
                    .collect();
                let first_arg = f.parameters.args.first().map(|p| p.parameter.name.as_str());
                let typ = if decorators.iter().any(|d| d == "@property") {
                    "property"
                } else if decorators
                    .iter()
                    .any(|d| d == "@staticmethod" || d == "@classmethod")
                    || first_arg == Some("self")
                {
                    "method"
                } else {
                    "function"
                };
                if decorators
                    .iter()
                    .any(|d| matches_any(d, self.ignore_decorators))
                {
                    return;
                }
                let name = f.name.as_str();
                let first = self.first_line(stmt);
                let last = self.last_line(stmt);
                let ignored = match typ {
                    "method" => {
                        is_special(name)
                            || ((PYTEST_METHODS.contains(&name) || name.starts_with("test_"))
                                && self.is_test)
                    }
                    "function" => {
                        (PYTEST_FUNCTIONS.contains(&name) || name.starts_with("test_"))
                            && self.is_test
                    }
                    _ => false,
                };
                self.define(typ, name, first, last, None, 60, ignored);
            }
            Stmt::ClassDef(c) => {
                if c.decorator_list
                    .iter()
                    .any(|d| matches_any(&decorator_name(&d.expression), self.ignore_decorators))
                {
                    return;
                }
                let name = c.name.as_str();
                let first = self.first_line(stmt);
                let last = self.last_line(stmt);
                let ignored = self.is_test && name.contains("Test");
                self.define("class", name, first, last, None, 60, ignored);
            }
            Stmt::Import(i) => {
                let line = self.lines.line(stmt.start());
                let last = self.last_line(stmt);
                for alias in &i.names {
                    let full = alias.name.as_str();
                    let name = full.split('.').next().unwrap_or(full);
                    let defined = alias.asname.as_ref().map_or(name, |a| a.as_str());
                    _ = self.result.imports.insert(defined.to_owned());
                    let ignored = self.is_init || defined == "*";
                    self.define("import", defined, line, last, None, 90, ignored);
                    if alias.asname.is_some() {
                        _ = self.result.used.insert(full.to_owned());
                    }
                }
            }
            Stmt::ImportFrom(i) => {
                if i.module
                    .as_ref()
                    .is_some_and(|m| m.as_str() == "__future__")
                {
                    return;
                }
                let line = self.lines.line(stmt.start());
                let last = self.last_line(stmt);
                for alias in &i.names {
                    let full = alias.name.as_str();
                    let name = full.split('.').next().unwrap_or(full);
                    let defined = alias.asname.as_ref().map_or(name, |a| a.as_str());
                    let ignored = self.is_init || defined == "*";
                    if !ignored {
                        _ = self.result.imports.insert(defined.to_owned());
                    }
                    self.define("import", defined, line, last, None, 90, ignored);
                    if alias.asname.is_some() {
                        _ = self.result.used.insert(full.to_owned());
                    }
                }
            }
            Stmt::Assign(a) => {
                let all = a
                    .targets
                    .iter()
                    .any(|t| matches!(t, Expr::Name(n) if n.id.as_str() == "__all__"));
                if all && let Expr::List(_) | Expr::Tuple(_) = a.value.as_ref() {
                    let elts = match a.value.as_ref() {
                        Expr::List(l) => &l.elts,
                        Expr::Tuple(t) => &t.elts,
                        _ => return,
                    };
                    for elt in elts {
                        if let Expr::StringLiteral(s) = elt {
                            _ = self.result.used.insert(s.value.to_str().to_owned());
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn visit_expr(&mut self, expr: &'a Expr) {
        visitor::walk_expr(self, expr);
        match expr {
            Expr::Name(n) => match n.ctx {
                ExprContext::Load | ExprContext::Del => {
                    let id = n.id.as_str();
                    if id != "object" && id != "self" {
                        _ = self.result.used.insert(id.to_owned());
                    }
                }
                ExprContext::Store => {
                    let line = self.lines.line(expr.start());
                    self.define_variable(n.id.as_str(), line, 60);
                }
                ExprContext::Invalid => {}
            },
            Expr::Attribute(a) => match a.ctx {
                ExprContext::Store => {
                    let line = self.lines.line(expr.start());
                    let last = self.last_line(expr);
                    self.define("attribute", a.attr.as_str(), line, last, None, 60, false);
                }
                ExprContext::Load => {
                    _ = self.result.used.insert(a.attr.as_str().to_owned());
                }
                _ => {}
            },
            Expr::BinOp(b) => {
                if let Expr::StringLiteral(s) = b.left.as_ref()
                    && b.op == Operator::Mod
                    && is_locals_call(&b.right)
                    && let Some(regex) = &*PERCENT_NAME
                {
                    for capture in regex.captures_iter(s.value.to_str()) {
                        if let Some(m) = capture.get(1) {
                            _ = self.result.used.insert(m.as_str().to_owned());
                        }
                    }
                }
            }
            Expr::Call(c) => {
                if let Expr::Name(func) = c.func.as_ref() {
                    let count = c.arguments.args.len();
                    let id = func.id.as_str();
                    if ((id == "getattr" && (2..=3).contains(&count))
                        || (id == "hasattr" && count == 2))
                        && let Some(Expr::StringLiteral(s)) = c.arguments.args.get(1)
                    {
                        _ = self.result.used.insert(s.value.to_str().to_owned());
                    }
                }
                if let Expr::Attribute(attr) = c.func.as_ref()
                    && attr.attr.as_str() == "format"
                    && let Expr::StringLiteral(s) = attr.value.as_ref()
                    && c.arguments
                        .keywords
                        .iter()
                        .any(|k| k.arg.is_none() && is_locals_call(&k.value))
                {
                    let text = s.value.to_str().to_owned();
                    self.format_names(&text);
                }
            }
            Expr::If(i) => {
                if always_false(&i.test) {
                    let first = self.lines.line(expr.start());
                    let last = self.last_line(i.body.as_ref());
                    self.report_unreachable(
                        "ternary",
                        first,
                        last,
                        "unsatisfiable 'ternary' condition".to_owned(),
                    );
                } else if always_true(&i.test) {
                    let first = self.lines.line(i.orelse.start());
                    let last = self.last_line(i.orelse.as_ref());
                    self.report_unreachable(
                        "ternary",
                        first,
                        last,
                        "unreachable 'else' expression".to_owned(),
                    );
                }
            }
            _ => {}
        }
    }

    fn visit_parameter(&mut self, parameter: &'a Parameter) {
        visitor::walk_parameter(self, parameter);
        let line = self.lines.line(parameter.start());
        self.define_variable(parameter.name.as_str(), line, 100);
    }

    fn visit_pattern_keyword(&mut self, keyword: &'a PatternKeyword) {
        visitor::walk_pattern_keyword(self, keyword);
        _ = self.result.used.insert(keyword.attr.as_str().to_owned());
    }
}

fn scan(
    file: usize,
    path: &Path,
    source: &str,
    ignore_names: &[Regex],
    ignore_decorators: &[Regex],
    is_test: bool,
) -> Result<FileResult> {
    let parsed = ruff_python_parser::parse_module(source)?;
    let module = parsed.syntax();
    let mut scanner = Scanner {
        file,
        path,
        is_test,
        is_init: path.file_name().is_some_and(|n| n == "__init__.py"),
        lines: Lines::new(source),
        noqa: noqa_lines(source),
        ignore_names,
        ignore_decorators,
        result: FileResult::default(),
        no_fall_through: BTreeSet::new(),
    };
    for stmt in &module.body {
        scanner.visit_stmt(stmt);
    }
    _ = scanner.statements(&module.body);
    for token in parsed.tokens() {
        if token.kind() == TokenKind::Comment
            && let Some(comment) = source.get(token.range().to_std_range())
        {
            scanner.type_comment(comment);
        }
    }
    let _ = scanner.path;
    Ok(scanner.result)
}

fn read_source(path: &Path) -> Option<String> {
    decode(&crate::engine::read_bytes(path)?)
        .map_err(|error| crate::skipped::report(path, &error))
        .ok()
}

fn decode(bytes: &[u8]) -> Result<String> {
    static DECLARED: LazyLock<Option<Regex>> = LazyLock::new(|| {
        Regex::new(r"^(?:[ \t\f]*(?:#.*)?\r?\n)?[ \t\f]*#.*?coding[:=][ \t]*([-\w.]+)").ok()
    });
    let start = String::from_utf8_lossy(bytes.get(..bytes.len().min(1024)).unwrap_or(bytes));
    let name = DECLARED
        .as_ref()
        .and_then(|declared| declared.captures(&start)?.get(1))
        .map_or("utf-8", |name| name.as_str());
    let label = name.to_lowercase().replace('_', "-");
    let encoding = match label.strip_suffix("-unix").unwrap_or(&label) {
        "latin-1" | "iso-latin-1" => Some(encoding_rs::WINDOWS_1252),
        "cp932" | "ms932" => Some(encoding_rs::SHIFT_JIS),
        "cp949" => Some(encoding_rs::EUC_KR),
        "cp936" => Some(encoding_rs::GBK),
        label => encoding_rs::Encoding::for_label(label.as_bytes()),
    };
    [encoding, Some(encoding_rs::UTF_8)]
        .into_iter()
        .flatten()
        .map(|encoding| encoding.decode(bytes))
        .find(|(_, _, invalid)| !invalid)
        .map(|(text, _, _)| text.into_owned())
        .with_context(|| format!("it is not valid {name}"))
}

fn is_test_file(path: &Path) -> bool {
    let text = path.to_string_lossy();
    ["*/test/*", "*/tests/*", "*/test*.py", "*[-_]test.py"]
        .iter()
        .filter_map(|p| fnmatch(p, false))
        .any(|r| r.is_match(&text))
}

fn collect(paths: &[PathBuf], exclude: &[Regex]) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for path in paths {
        if path.is_file() {
            out.push(path.clone());
        } else if path.is_dir() {
            let walker = ignore::WalkBuilder::new(path)
                .standard_filters(false)
                .build();
            let mut found: Vec<PathBuf> = walker
                .flatten()
                .filter(|e| e.file_type().is_some_and(|t| !t.is_dir()))
                .map(ignore::DirEntry::into_path)
                .filter(|p| p.extension().is_some_and(|e| e == "py"))
                .collect();
            found.sort();
            out.extend(found);
        }
    }
    let mut seen = BTreeSet::new();
    out.retain(|p| seen.insert(p.clone()) && !excluded(exclude, p));
    out
}

fn separators(text: &str) -> String {
    if cfg!(windows) {
        text.replace('\\', "/")
    } else {
        text.to_owned()
    }
}

fn excluded(exclude: &[Regex], path: &Path) -> bool {
    let text = separators(&path.to_string_lossy());
    exclude.iter().any(|pattern| pattern.is_match(&text))
}

fn display(path: &Path, cwd: &Path) -> String {
    path.strip_prefix(cwd)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

#[derive(Debug, Default)]
struct VultureConfig {
    paths: Vec<String>,
    exclude: Vec<String>,
    ignore_names: Vec<String>,
    ignore_decorators: Vec<String>,
    min_confidence: Option<u8>,
}

fn vulture_config(root: &Path) -> VultureConfig {
    let Ok(text) = crate::engine::read_text(root.join("pyproject.toml")) else {
        return VultureConfig::default();
    };
    let Ok(doc) = text.parse::<toml::Table>() else {
        return VultureConfig::default();
    };
    let Some(table) = doc.get("tool").and_then(|t| t.get("vulture")) else {
        return VultureConfig::default();
    };
    let list = |key: &str| -> Vec<String> {
        table
            .get(key)
            .and_then(toml::Value::as_array)
            .map_or_default(|a| {
                a.iter()
                    .filter_map(toml::Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
    };
    VultureConfig {
        paths: list("paths"),
        exclude: list("exclude"),
        ignore_names: list("ignore_names"),
        ignore_decorators: list("ignore_decorators"),
        min_confidence: table
            .get("min_confidence")
            .and_then(toml::Value::as_integer)
            .and_then(|v| u8::try_from(v).ok()),
    }
}

pub(crate) fn analyze(root: &Path, cwd: &Path, options: &PythonOptions) -> Vec<Finding> {
    let config = vulture_config(root);
    let pick = |cli: &[String], file: Vec<String>| if cli.is_empty() { file } else { cli.to_vec() };
    let ignore_names: Vec<Regex> = pick(&options.ignore_names, config.ignore_names)
        .iter()
        .filter_map(|p| fnmatch(p, true))
        .collect();
    let ignore_decorators: Vec<Regex> = pick(&options.ignore_decorators, config.ignore_decorators)
        .iter()
        .filter_map(|p| fnmatch(p, true))
        .collect();
    let exclude: Vec<Regex> = pick(&options.exclude, config.exclude)
        .iter()
        .map(|p| {
            if p.contains(['*', '?', '[']) {
                p.clone()
            } else {
                format!("*{p}*")
            }
        })
        .filter_map(|p| fnmatch(&separators(&p), false))
        .collect();
    let min_confidence = if options.min_confidence > 0 {
        options.min_confidence
    } else {
        config.min_confidence.unwrap_or(0)
    };
    let mut targets = options.paths.clone();
    let only_base = targets.len() == 1 && targets.first().is_some_and(|p| p == root);
    if only_base && !config.paths.is_empty() {
        targets = config.paths.iter().map(|p| root.join(p)).collect();
    }
    let files = collect(&targets, &exclude);
    let results: Vec<FileResult> = files
        .par_iter()
        .enumerate()
        .filter_map(|(index, path)| {
            let result = scan(
                index,
                path,
                &read_source(path)?,
                &ignore_names,
                &ignore_decorators,
                is_test_file(path),
            );
            if let Err(error) = &result {
                crate::skipped::report(path, error);
            }
            result.ok()
        })
        .collect();
    let mut names: Vec<String> = files.iter().map(|p| display(p, cwd)).collect();
    let mut items: Vec<Item> = Vec::new();
    let mut used: BTreeSet<String> = BTreeSet::new();
    let mut imports: BTreeSet<String> = BTreeSet::new();
    for result in results {
        items.extend(result.items);
        used.extend(result.used);
        imports.extend(result.imports);
    }
    for (module, source) in WHITELISTS {
        if !imports.contains(*module) {
            continue;
        }
        let virtual_path = PathBuf::from(format!("whitelists/{module}_whitelist.py"));
        if excluded(&exclude, &virtual_path) {
            continue;
        }
        let index = names.len();
        names.push(virtual_path.to_string_lossy().into_owned());
        if let Ok(result) = scan(
            index,
            &virtual_path,
            source,
            &ignore_names,
            &ignore_decorators,
            false,
        ) {
            items.extend(result.items);
            used.extend(result.used);
        }
    }
    let mut unused: Vec<Item> = Vec::new();
    for typ in TYPES {
        let mut seen = BTreeSet::new();
        let mut group: Vec<Item> = items
            .iter()
            .filter(|i| i.typ == *typ && (*typ == "unreachable_code" || !used.contains(&i.name)))
            .filter(|i| seen.insert((i.file, i.first, i.name.clone())))
            .cloned()
            .collect();
        if *typ != "unreachable_code" {
            group.sort_by_key(|i| i.name.to_lowercase());
        }
        unused.extend(group);
    }
    unused.retain(|i| i.confidence >= min_confidence);
    unused.sort_by(|a, b| {
        let fa = names.get(a.file).map(|s| s.to_lowercase());
        let fb = names.get(b.file).map(|s| s.to_lowercase());
        (fa, a.first).cmp(&(fb, b.first))
    });
    let mut findings: Vec<Finding> = unused
        .into_iter()
        .map(|item| Finding {
            lang: "python",
            file: names.get(item.file).cloned().unwrap_or_default(),
            line: item.first,
            col: None,
            last_line: item.last,
            code: error_code(item.typ).to_owned(),
            kind: item.typ.to_owned(),
            name: item.name,
            message: item.message,
            confidence: Some(item.confidence),
        })
        .collect();
    if options.deps {
        findings.extend(deps::analyze(root, cwd));
    }

    findings
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(source: &str) -> Vec<(String, usize, u8)> {
        let result = scan(0, Path::new("/x/mod.py"), source, &[], &[], false).unwrap_or_default();
        let mut out: Vec<(String, usize, u8)> = result
            .items
            .iter()
            .filter(|i| i.typ == "unreachable_code" || !result.used.contains(&i.name))
            .map(|i| (i.message.clone(), i.first, i.confidence))
            .collect();
        out.sort_by_key(|o| o.1);
        out
    }

    #[test]
    fn vulture_semantics() {
        let found = run(
            "import os\nimport sys\n\ndef used(a):\n    return a\n    print(1)\n\ndef unused():\n    pass\n\nprint(used(sys))\nif False:\n    x = 1\n",
        );
        let messages: Vec<&str> = found.iter().map(|f| f.0.as_str()).collect();
        assert!(
            messages.contains(&"unused import 'os'"),
            "import: {messages:?}"
        );
        assert!(
            messages.contains(&"unused function 'unused'"),
            "function: {messages:?}"
        );
        assert!(
            messages.contains(&"unreachable code after 'return'"),
            "return: {messages:?}"
        );
        assert!(
            messages.contains(&"unsatisfiable 'if' condition"),
            "if: {messages:?}"
        );
        assert!(!messages.iter().any(|m| m.contains("'sys'")), "sys used");
    }

    #[test]
    fn names_in_type_comments_are_used() {
        let found = run(concat!(
            "from typing import Any, Dict, List, Optional, Text\n",
            "import socket\n",
            "import unused\n",
            "def f(x, *a, **k):\n",
            "    # type: (Any, *List[int], **Dict[str, socket.socket]) -> Optional[int]\n",
            "    y = []  #type: Text\n",
            "    z = 1  # type: ignore[unused]\n",
            "    return x, a, k, y, z\n",
            "f(1)\n",
        ));
        let messages: Vec<&str> = found.iter().map(|f| f.0.as_str()).collect();
        assert_eq!(messages, ["unused import 'unused'"]);
    }

    #[test]
    fn fnmatch_patterns() {
        assert!(
            fnmatch("*/tests/*", false).is_some_and(|r| r.is_match("/a/TESTS/b.py")),
            "case insensitive"
        );
        assert!(
            fnmatch("visit_*", true).is_some_and(|r| r.is_match("visit_Name")),
            "prefix"
        );
    }

    #[test]
    fn sources_are_read_in_their_declared_encoding() {
        let latin = b"#!/usr/bin/env python\n# -*- coding: latin-1 -*-\nx = '\xe9'\n";
        assert!(decode(latin).unwrap().ends_with("x = 'é'\n"));
        let japanese = b"# coding: shift_jis\nx = '\x95\x5c'\n";
        assert!(decode(japanese).unwrap().ends_with("x = '表'\n"));
        assert_eq!(decode(b"\xef\xbb\xbfx = 1\n").unwrap(), "x = 1\n");
        let late = b"x = 1\ny = 2\n# coding: latin-1\nz = '\xe9'\n";
        assert_eq!(
            decode(late).unwrap_err().to_string(),
            "it is not valid utf-8"
        );
        assert_eq!(
            decode(b"# coding: nothing\nx = '\xe9'\n")
                .unwrap_err()
                .to_string(),
            "it is not valid nothing"
        );
        for name in ["utf-8-", "utf-8-unix", "nothing"] {
            let source = format!("# -*- coding: {name}*-\nx = 'é'\n");
            assert_eq!(decode(source.as_bytes()).unwrap(), source);
        }
    }
}
