#![expect(
    clippy::excessive_nesting,
    reason = "AST, glob and graph walks mirror nested node shapes"
)]

use std::cell::Cell;
use std::collections::{BTreeSet, HashMap};
use std::path::Path;

use oxc_allocator::Allocator;
use oxc_ast::ast::{
    Argument, BinaryOperator, BindingPattern, Comment, Declaration, ExportDefaultDeclarationKind,
    Expression, ImportDeclarationSpecifier, ImportOrExportKind, JSXMemberExpression,
    JSXMemberExpressionObject, ModuleExportName, ObjectPropertyKind, Program, PropertyKey,
    RegExpFlags, Statement, StaticMemberExpression, TSEnumMemberName, TSModuleReference,
    TSQualifiedName, TSTypeName, TSTypeQuery, TSTypeQueryExprName, VariableDeclarator,
};
use oxc_ast_visit::{Visit, walk};
use oxc_parser::Parser;
use oxc_span::SourceType;
use oxc_str::JSStr;
use serde_json::Value as Json;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ExportKind {
    Variable,
    Function,
    Class,
    Enum,
    Type,
    Interface,
    Namespace,
    Unknown,
}

impl ExportKind {
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Variable => "variable",
            Self::Function => "function",
            Self::Class => "class",
            Self::Enum => "enum",
            Self::Type => "type",
            Self::Interface => "interface",
            Self::Namespace => "namespace",
            Self::Unknown => "unknown",
        }
    }

    pub(crate) const fn is_type(self) -> bool {
        matches!(self, Self::Type | Self::Interface)
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Member {
    pub(crate) name: String,
    pub(crate) pos: u32,
}

#[derive(Debug, Clone)]
pub(crate) struct Export {
    pub(crate) name: String,
    pub(crate) local: Option<String>,
    pub(crate) kind: ExportKind,
    pub(crate) pos: u32,
    pub(crate) members: Vec<Member>,
    pub(crate) public: bool,
    pub(crate) fix: Option<(u32, u32)>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Binding {
    pub(crate) name: String,
    pub(crate) members: Option<BTreeSet<String>>,
}

#[derive(Debug, Clone)]
pub(crate) struct Import {
    pub(crate) specifier: String,
    pub(crate) pos: u32,
    pub(crate) names: Vec<Binding>,
    pub(crate) all: bool,
    pub(crate) type_only: bool,
    pub(crate) namespace: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct ImportGlob {
    pub(crate) folder: Option<String>,
    pub(crate) patterns: Vec<String>,
    pub(crate) filter: Option<String>,
}

#[derive(Debug, Clone)]
pub(crate) enum ReExportKind {
    Named { imported: String, exported: String },
    Star,
    Namespace { exported: String },
}

#[derive(Debug, Clone)]
pub(crate) struct ReExport {
    pub(crate) specifier: String,
    pub(crate) at: u32,
    pub(crate) typed: bool,
    pub(crate) pos: u32,
    pub(crate) kind: ReExportKind,
}

#[derive(Debug, Clone)]
pub(crate) struct Input {
    pub(crate) text: String,
    pub(crate) in_files: bool,
}

#[derive(Debug, Default)]
pub(crate) struct Module {
    pub(crate) imports: Vec<Import>,
    pub(crate) globs: Vec<ImportGlob>,
    pub(crate) urls: Vec<(u32, String)>,
    pub(crate) exports: Vec<Export>,
    pub(crate) reexports: Vec<ReExport>,
    pub(crate) strings: Vec<String>,
    pub(crate) inputs: Vec<Input>,
    pub(crate) folders: Vec<String>,
    pub(crate) patterns: Vec<String>,
    pub(crate) local: HashMap<String, Usage>,
    pub(crate) lines: Vec<u32>,
}

impl Module {
    pub(crate) fn line_col(&self, pos: u32) -> (usize, usize) {
        let line = self.lines.partition_point(|start| *start <= pos);
        let start = line
            .checked_sub(1)
            .and_then(|i| self.lines.get(i))
            .copied()
            .unwrap_or(0);
        (line.max(1), (pos - start) as usize + 1)
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Usage {
    pub(crate) whole: bool,
    pub(crate) typed: bool,
    pub(crate) members: BTreeSet<String>,
}

pub(crate) const SCRIPT_EXTENSIONS: &[&str] = &[
    "js", "mjs", "cjs", "jsx", "ts", "tsx", "mts", "cts", "vue", "svelte", "astro", "mdx", "gjs",
    "gts",
];

fn text(value: JSStr<'_>) -> String {
    value
        .as_str()
        .map_or_else(|| value.display().to_string(), str::to_owned)
}

fn export_name(name: &ModuleExportName<'_>) -> String {
    name.name().as_str().to_owned()
}

fn source_type(path: &Path) -> SourceType {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    match ext {
        "vue" | "svelte" | "astro" | "mdx" => SourceType::tsx(),
        "gjs" | "gts" => SourceType::ts(),
        _ => SourceType::from_path(path).map_or_else(
            |_| SourceType::tsx(),
            |st| {
                if st.is_javascript() {
                    st.with_jsx(true)
                } else {
                    st
                }
            },
        ),
    }
}

pub(crate) fn blank(source: &str, keep: &[(usize, usize)]) -> String {
    let mut out = String::with_capacity(source.len());
    for (index, ch) in source.char_indices() {
        let kept = keep
            .iter()
            .any(|(start, end)| index >= *start && index < *end);
        if kept || ch == '\n' {
            out.push(ch);
        } else {
            for _ in 0..ch.len_utf8() {
                out.push(' ');
            }
        }
    }
    out
}

pub(crate) fn script_blocks(source: &str) -> Vec<(usize, usize)> {
    let mut keep = Vec::new();
    let lower = source.to_ascii_lowercase();
    let mut from = 0;
    while let Some(open) = lower.get(from..).and_then(|s| s.find("<script")) {
        let open = from + open;
        let Some(tag_end) = lower.get(open..).and_then(|s| s.find('>')) else {
            break;
        };
        let body = open + tag_end + 1;
        let Some(close) = lower.get(body..).and_then(|s| s.find("</script")) else {
            break;
        };
        keep.push((body, body + close));
        from = body + close;
    }
    keep
}

fn frontmatter(source: &str) -> Option<(usize, usize)> {
    let trimmed = source.trim_start();
    let lead = source.len() - trimmed.len();
    let rest = trimmed.strip_prefix("---")?;
    let end = rest.find("\n---")?;
    Some((lead + 3, lead + 3 + end))
}

fn mdx_blocks(source: &str) -> Vec<(usize, usize)> {
    let mut keep = Vec::new();
    let mut offset = 0;
    let mut active: Option<usize> = None;
    let mut fence = false;
    for line in source.split_inclusive('\n') {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") {
            fence = !fence;
        }
        if !fence
            && active.is_none()
            && (trimmed.starts_with("import ") || trimmed.starts_with("export "))
        {
            active = Some(offset);
        }
        if let Some(start) = active
            && line.trim().is_empty()
        {
            keep.push((start, offset));
            active = None;
        }
        offset += line.len();
    }
    if let Some(start) = active {
        keep.push((start, offset));
    }
    keep
}

fn template_start(source: &str) -> Option<usize> {
    let bytes = source.as_bytes();
    let last_close = memchr::memmem::rfind(bytes, b"*/").unwrap_or(0);
    let mut at = 0;
    while let Some(byte) = bytes.get(at) {
        let rest = bytes.get(at..)?;
        let skip =
            |end: &[u8]| memchr::memmem::find(rest, end).map_or(1, |found| found + end.len());
        at += match byte {
            b'<' if rest.starts_with(b"<template") => return Some(at),
            b'/' if rest.starts_with(b"//") => skip(b"\n"),
            b'/' if rest.starts_with(b"/*") && at < last_close => skip(b"*/"),
            b'/' if starts_pattern(bytes.get(..at)?) => pattern_length(rest),
            b'"' | b'\'' | b'`' => quoted_length(rest, *byte),
            _ => 1,
        };
    }
    None
}

fn starts_pattern(before: &[u8]) -> bool {
    let before = before.trim_ascii_end();
    before
        .last()
        .is_none_or(|byte| b"(,=:[!&|?{};+-*%~^<>".contains(byte))
        || [b"return".as_slice(), b"typeof", b"case"]
            .iter()
            .any(|word| before.ends_with(word))
}

fn pattern_length(bytes: &[u8]) -> usize {
    let mut at = 1;
    let mut class = false;
    while let Some(byte) = bytes.get(at) {
        at += 1;
        match byte {
            b'\n' => return 1,
            b'\\' => at += 1,
            b'[' => class = true,
            b']' => class = false,
            b'/' if !class => return at,
            _ => {}
        }
    }
    1
}

fn quoted_length(bytes: &[u8], quote: u8) -> usize {
    let mut at = 1;
    while let Some(byte) = bytes.get(at) {
        at += match byte {
            b'\\' => 2,
            b'\n' if quote != b'`' => return at,
            byte if *byte == quote => return at + 1,
            _ => 1,
        };
    }
    1
}

fn without_templates(source: &str) -> String {
    let mut out = String::with_capacity(source.len());
    let mut rest = source;
    while let Some(start) = template_start(rest) {
        let (before, template) = rest.split_at(start);
        let end = template
            .find("</template>")
            .map_or(template.len(), |at| at + "</template>".len());
        let (template, after) = template.split_at(end);
        out.push_str(before);
        out.push_str("null");
        out.push_str(&blank(template.get(4..).unwrap_or(""), &[]));
        rest = after;
    }
    out.push_str(rest);
    out
}

pub(crate) fn script_source(path: &Path, source: &str) -> String {
    match path.extension().and_then(|e| e.to_str()) {
        Some("vue" | "svelte") => blank(source, &script_blocks(source)),
        Some("astro") => {
            let mut keep = script_blocks(source);
            keep.extend(frontmatter(source));
            blank(source, &keep)
        }
        Some("mdx") => blank(source, &mdx_blocks(source)),
        Some("gjs" | "gts") => without_templates(source),
        _ => source.to_owned(),
    }
}

pub(crate) fn config_aliases(path: &Path, source: &str) -> Vec<(String, String)> {
    let allocator = Allocator::default();
    let ret = Parser::new(&allocator, source, source_type(path)).parse();
    let mut finder = AliasFinder::default();
    finder.visit_program(&ret.program);
    finder.found
}

#[derive(Default)]
struct AliasFinder {
    found: Vec<(String, String)>,
    texts: Texts,
}

fn mapped_module(pattern: &str, target: &str) -> Option<(String, String)> {
    let name = pattern.strip_prefix('^')?;
    let target = target.strip_prefix("<rootDir>/")?;
    if let Some(name) = name
        .strip_suffix("(/.*)$")
        .or_else(|| name.strip_suffix("/(.*)$"))
        .or_else(|| name.strip_suffix("/(.*)"))
    {
        let folder = target.strip_suffix("$1")?.trim_end_matches('/');
        return is_plain(name).then(|| (name.to_owned(), folder.to_owned()));
    }
    let name = name.strip_suffix('$')?;
    (is_plain(name) && !target.contains('$')).then(|| (format!("{name}$"), target.to_owned()))
}

fn is_plain(name: &str) -> bool {
    !name.is_empty() && !name.contains(['(', ')', '[', ']', '*', '+', '?', '|', '\\', '^', '$'])
}

impl AliasFinder {
    fn target(&self, expression: &Expression<'_>) -> Option<String> {
        named_path(expression, &self.texts)
    }

    fn read(&mut self, name: &str, value: &Expression<'_>) {
        let mapper = name == "moduleNameMapper";
        if !mapper && name != "alias" && name != "aliases" {
            return;
        }
        match value.get_inner_expression() {
            Expression::ObjectExpression(object) => {
                for (key, value) in properties(object) {
                    let targets: Vec<String> = match value.get_inner_expression() {
                        Expression::ArrayExpression(list) => list
                            .elements
                            .iter()
                            .filter_map(|item| self.target(item.as_expression()?))
                            .collect(),
                        value => self.target(value).into_iter().collect(),
                    };
                    self.found.extend(targets.into_iter().filter_map(|target| {
                        if mapper {
                            mapped_module(&key, &target)
                        } else {
                            Some((key.clone(), target))
                        }
                    }));
                }
            }
            Expression::ArrayExpression(items) => {
                for item in items.elements.iter().filter_map(|e| e.as_expression()) {
                    let Expression::ObjectExpression(object) = item.get_inner_expression() else {
                        continue;
                    };
                    let fields = properties(object);
                    let field = |name: &str| {
                        fields
                            .iter()
                            .find(|(key, _)| key == name)
                            .and_then(|(_, value)| self.target(value))
                    };
                    let alias = field("find").zip(field("replacement"));
                    self.found.extend(alias);
                }
            }
            _ => {}
        }
    }
}

impl<'a> Visit<'a> for AliasFinder {
    fn visit_variable_declarator(&mut self, it: &VariableDeclarator<'a>) {
        if let (BindingPattern::BindingIdentifier(id), Some(value)) = (&it.id, &it.init) {
            self.read(id.name.as_str(), value);
            if let Some(text) = self.target(value) {
                drop(self.texts.insert(id.name.as_str().to_owned(), text));
            }
        }
        walk::walk_variable_declarator(self, it);
    }

    fn visit_call_expression(&mut self, it: &oxc_ast::ast::CallExpression<'a>) {
        if let Expression::StaticMemberExpression(member) = &it.callee
            && member.object.is_specific_id("Object")
            && member.property.name == "assign"
            && let [Argument::Identifier(target), values @ ..] = it.arguments.as_slice()
        {
            for value in values.iter().filter_map(Argument::as_expression) {
                self.read(target.name.as_str(), value);
            }
        }
        walk::walk_call_expression(self, it);
    }

    fn visit_object_property(&mut self, it: &oxc_ast::ast::ObjectProperty<'a>) {
        if let Some(name) = it.key.static_name() {
            self.read(name.as_str().unwrap_or(""), &it.value);
        }
        walk::walk_object_property(self, it);
    }
}

fn properties<'e, 'a>(
    object: &'e oxc_ast::ast::ObjectExpression<'a>,
) -> Vec<(String, &'e Expression<'a>)> {
    object
        .properties
        .iter()
        .filter_map(|property| match property {
            ObjectPropertyKind::ObjectProperty(p) => {
                Some((p.key.static_name()?.as_str()?.to_owned(), &p.value))
            }
            _ => None,
        })
        .collect()
}

type Texts = HashMap<String, String>;

fn joins_paths(call: &oxc_ast::ast::CallExpression<'_>) -> bool {
    let name = match &call.callee {
        Expression::StaticMemberExpression(member) => {
            let names_module = match &member.object {
                Expression::Identifier(id) => id.name != "Promise",
                Expression::StaticMemberExpression(_) => true,
                Expression::CallExpression(call) => call.callee.is_specific_id("require"),
                _ => false,
            };
            if !names_module {
                return false;
            }
            member.property.name.as_str()
        }
        Expression::Identifier(id) => id.name.as_str(),
        _ => return false,
    };
    matches!(name, "join" | "resolve")
}

fn is_path_part(expression: &Expression<'_>) -> bool {
    match expression.get_inner_expression() {
        Expression::StringLiteral(_) | Expression::TemplateLiteral(_) => true,
        Expression::CallExpression(call) => joins_paths(call),
        _ => false,
    }
}

const PATH_LENGTH: usize = 4096;

fn is_config_folder(expression: &Expression<'_>) -> bool {
    match expression {
        Expression::Identifier(id) => id.name == "__dirname",
        Expression::StaticMemberExpression(member) => {
            matches!(member.object, Expression::ImportMeta(_)) && member.property.name == "dirname"
        }
        _ => false,
    }
}

fn below(folder: &Expression<'_>, rest: &str, texts: &Texts) -> Option<String> {
    if is_config_folder(folder) {
        return Some(rest.trim_start_matches('/').to_owned());
    }
    Some(format!("{}{rest}", named_path(folder, texts)?))
}

fn named_path(expression: &Expression<'_>, texts: &Texts) -> Option<String> {
    path_text(expression, texts).filter(|path| path.len() <= PATH_LENGTH)
}

fn path_text(expression: &Expression<'_>, texts: &Texts) -> Option<String> {
    let strings = |arguments: &[Argument<'_>]| {
        arguments
            .iter()
            .filter_map(Argument::as_expression)
            .filter_map(|argument| named_path(argument, texts))
            .collect::<Vec<_>>()
    };
    match expression.get_inner_expression() {
        Expression::Identifier(id) => texts.get(id.name.as_str()).cloned(),
        Expression::CallExpression(call) => {
            let mut parts = strings(&call.arguments);
            if joins_paths(call) && !parts.is_empty() {
                Some(parts.join("/"))
            } else {
                parts.pop()
            }
        }
        Expression::NewExpression(new) => strings(&new.arguments).pop(),
        Expression::TemplateLiteral(template) if !template.expressions.is_empty() => {
            let [first, rest] = template.quasis.as_slice() else {
                return None;
            };
            if !first.value.raw.is_empty() {
                return None;
            }
            let rest = rest.value.cooked.map(text)?;
            below(template.expressions.first()?, &rest, texts)
        }
        Expression::BinaryExpression(sum) if sum.operator == BinaryOperator::Addition => {
            below(&sum.left, &named_path(&sum.right, texts)?, texts)
        }
        other => literal_specifier(other).map(|(value, _)| value),
    }
}

fn line_starts(source: &str) -> Vec<u32> {
    let mut lines = vec![0];
    for (index, byte) in source.bytes().enumerate() {
        if byte == b'\n' {
            lines.push(u32::try_from(index + 1).unwrap_or(u32::MAX));
        }
    }
    lines
}

fn starts_at_module_scope(expression: &Expression<'_>) -> bool {
    match expression {
        Expression::CallExpression(call) => {
            call.callee.is_specific_id("require") || starts_at_module_scope(&call.callee)
        }
        Expression::StaticMemberExpression(member) => {
            member.object.is_specific_id("module")
                || member.object.is_specific_id("exports")
                || starts_at_module_scope(&member.object)
        }
        Expression::AssignmentExpression(assignment) => {
            assignment
                .left
                .as_member_expression()
                .is_some_and(|target| {
                    target.object().is_specific_id("module")
                        || target.object().is_specific_id("exports")
                        || starts_at_module_scope(target.object())
                })
                || starts_at_module_scope(&assignment.right)
        }
        _ => false,
    }
}

pub(crate) fn is_module(path: &Path, raw: &str) -> bool {
    if path
        .extension()
        .is_none_or(|ext| ext != "js" && ext != "mjs")
    {
        return true;
    }
    let allocator = Allocator::default();
    let ret = Parser::new(&allocator, raw, source_type(path)).parse();
    ret.program.body.iter().any(|statement| match statement {
        Statement::VariableDeclaration(declaration) => declaration
            .declarations
            .iter()
            .filter_map(|declarator| declarator.init.as_ref())
            .any(starts_at_module_scope),
        Statement::ExpressionStatement(statement) => starts_at_module_scope(&statement.expression),
        statement => statement.is_module_declaration(),
    })
}

pub(crate) fn parse(path: &Path, raw: &str, strings: bool) -> Module {
    let source = script_source(path, raw);
    let allocator = Allocator::default();
    let ret = Parser::new(&allocator, &source, source_type(path)).parse();
    let mut module = Module {
        lines: line_starts(&source),
        ..Module::default()
    };
    let program = &ret.program;
    let mut collector = Collector {
        uses: HashMap::new(),
        urls: Vec::new(),
        imports: Vec::new(),
        globs: Vec::new(),
        strings: Vec::new(),
        inputs: Vec::new(),
        folders: Vec::new(),
        joined: false,
        patterns: Vec::new(),
        keys: Vec::new(),
        collect_strings: strings,
    };
    collector.visit_program(program);
    if source != raw {
        outside_scripts(program, raw, &source, &mut collector.uses);
    }
    references(program, &source, &mut module);
    declarations(program, &source, &mut module, &collector.uses);
    module.imports.extend(collector.imports);
    module.globs = collector.globs;
    for import in module.imports.extract_if(.., |i| {
        i.specifier.starts_with('.') && i.specifier.contains('*')
    }) {
        module.globs.push(ImportGlob {
            patterns: vec![import.specifier],
            ..ImportGlob::default()
        });
    }
    module.urls = collector.urls;
    module.strings = collector.strings;
    module.inputs = collector.inputs;
    module.folders = collector.folders;
    if path
        .extension()
        .is_some_and(|ext| ext == "svelte" || ext == "mdx")
    {
        module.exports.clear();
    }
    module.patterns = collector.patterns;
    module.local = collector
        .uses
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v))
        .collect();
    module
}

fn outside_scripts<'a>(
    program: &Program<'a>,
    raw: &str,
    source: &str,
    uses: &mut HashMap<&'a str, Usage>,
) {
    let part_of_name = |c: char| c.is_alphanumeric() || matches!(c, '_' | '$');
    for statement in &program.body {
        let Statement::ImportDeclaration(import) = statement else {
            continue;
        };
        for specifier in import.specifiers.iter().flatten() {
            let ImportDeclarationSpecifier::ImportNamespaceSpecifier(namespace) = specifier else {
                continue;
            };
            let name = namespace.local.name.as_str();
            let outside = raw.match_indices(name).any(|(at, _)| {
                let end = at + name.len();
                source.get(at..end) != Some(name)
                    && !raw
                        .get(..at)
                        .is_some_and(|before| before.ends_with(part_of_name))
                    && !raw
                        .get(end..)
                        .is_some_and(|after| after.starts_with(part_of_name))
            });
            if outside {
                uses.entry(name).or_default().whole = true;
            }
        }
    }
}

const TYPE_TAGS: &[&str] = &[
    "arg",
    "argument",
    "augments",
    "callback",
    "const",
    "constant",
    "enum",
    "exception",
    "extends",
    "implements",
    "member",
    "module",
    "namespace",
    "param",
    "prop",
    "property",
    "return",
    "returns",
    "satisfies",
    "template",
    "this",
    "throw",
    "throws",
    "type",
    "typedef",
    "var",
    "yield",
    "yields",
];

fn comment_imports(comment: &Comment, content: &str, leading: bool, out: &mut Vec<Import>) {
    let pos = comment.content_span().start;
    let mut push = |specifier: &str, names: Vec<Binding>, all: bool| {
        out.push(Import {
            specifier: specifier.to_owned(),
            pos,
            names,
            all,
            type_only: true,
            namespace: None,
        });
    };
    for (at, _) in content.match_indices('@') {
        let part = content.get(at + 1..).unwrap_or("");
        let end = part
            .find(|c: char| !c.is_ascii_alphanumeric() && c != '-')
            .unwrap_or(part.len());
        let (tag, rest) = part.split_at(end);
        let rest = rest.trim_start();
        match tag {
            "vitest-environment" | "jest-environment" if leading => {
                let name = rest
                    .split(|c: char| {
                        !c.is_ascii_alphanumeric() && !matches!(c, '@' | '_' | '.' | '/' | '-')
                    })
                    .next()
                    .unwrap_or("");
                let package = match (tag, name) {
                    ("jest-environment", "jsdom") => "jest-environment-jsdom",
                    (_, "edge-runtime") => "@edge-runtime/vm",
                    (_, "node" | "") => continue,
                    _ => name,
                };
                push(package, Vec::new(), false);
            }
            "import" if comment.is_block() && starts_line(content.get(..at).unwrap_or("")) => {
                if let Some((source, names)) = documented_import(rest) {
                    push(source, names.clone(), names.is_empty());
                }
            }
            _ => {}
        }
    }
    if comment.is_line() {
        return;
    }
    let mut from = 0;
    let mut braces = Braces::default();
    while let Some(at) = content.get(from..).and_then(|rest| rest.find("import(")) {
        let start = from + at;
        from = start + "import(".len();
        if !braces.typed(content, start) {
            continue;
        }
        let Some((inside, after)) = content.get(from..).and_then(|rest| rest.split_once(')'))
        else {
            break;
        };
        let Some(source) = first_string(inside) else {
            continue;
        };
        let name: String = after
            .strip_prefix('.')
            .unwrap_or("")
            .chars()
            .take_while(|c| c.is_alphanumeric() || matches!(c, '_' | '$'))
            .collect();
        let names = if name.is_empty() {
            Vec::new()
        } else {
            vec![Binding {
                name,
                members: None,
            }]
        };
        push(source, names.clone(), names.is_empty());
    }
}

fn documented_import(text: &str) -> Option<(&str, Vec<Binding>)> {
    let (clause, source) = text.split_at_checked(text.find(['"', '\'', '@'])?)?;
    let source = first_string(source)?;
    let clause = clause
        .split('\n')
        .enumerate()
        .map(|(at, line)| {
            let line = line.trim_start();
            if at == 0 {
                line
            } else {
                line.strip_prefix('*').unwrap_or(line)
            }
        })
        .collect::<Vec<_>>()
        .join(" ");
    if clause.trim().is_empty() {
        return Some((source, Vec::new()));
    }
    let clause = clause
        .trim_end()
        .strip_suffix("from")
        .filter(|rest| rest.ends_with(|c: char| c.is_whitespace() || c == '}'))?
        .trim();
    let (head, listed) = match clause.split_once('{') {
        Some((head, rest)) => (head, rest.strip_suffix('}')?),
        None if clause.is_empty() => return None,
        None => (clause, ""),
    };
    let words: Vec<&str> = head
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|word| !word.is_empty())
        .collect();
    let is_name = |word: &str| {
        word.chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '$'))
    };
    let default = match words.as_slice() {
        ["*", "as", name] | [_, "*", "as", name] if is_name(name) => {
            return Some((source, Vec::new()));
        }
        [] | ["type"] => None,
        [name] | ["type", name] if is_name(name) => Some("default"),
        _ => return None,
    };
    let listed = listed.split(',').filter_map(|name| {
        let mut words = name.split_whitespace();
        match (words.next()?, words.next()) {
            ("type", Some(name)) if name != "as" => Some(name),
            (name, _) => Some(name),
        }
    });
    let names = default
        .into_iter()
        .chain(listed)
        .map(|name| Binding {
            name: name.to_owned(),
            members: None,
        })
        .collect();
    Some((source, names))
}

fn starts_line(before: &str) -> bool {
    before
        .rsplit('\n')
        .next()
        .is_some_and(|line| line.chars().all(|c| c.is_whitespace() || c == '*'))
}

fn first_string(text: &str) -> Option<&str> {
    let text = text.trim_start();
    let quote = text.chars().next().filter(|c| matches!(c, '"' | '\''))?;
    let (source, _) = text.get(1..)?.split_once(quote)?;
    (!source.is_empty() && !source.contains('\n')).then_some(source)
}

#[derive(Default)]
struct Braces {
    at: usize,
    open: Vec<bool>,
    typed_line: bool,
}

impl Braces {
    fn typed(&mut self, content: &str, until: usize) -> bool {
        let part = content.get(self.at..until).unwrap_or("");
        for (at, c) in part.char_indices() {
            match c {
                '\n' => self.typed_line = false,
                '@' => {
                    let rest = content.get(self.at + at + 1..).unwrap_or("");
                    let tag = rest.split(|c: char| !c.is_ascii_alphanumeric()).next();
                    self.typed_line |= tag.is_some_and(|tag| TYPE_TAGS.contains(&tag));
                }
                '{' => self
                    .open
                    .push(self.typed_line || self.open.last() == Some(&true)),
                '}' => _ = self.open.pop(),
                _ => {}
            }
        }
        self.at = until;
        self.open.last() == Some(&true)
    }
}

fn references(program: &Program<'_>, source: &str, module: &mut Module) {
    let first = program.body.first().map_or(u32::MAX, |s| s.span().start);
    for comment in &program.comments {
        let span = comment.content_span();
        let Some(content) = source.get(span.start as usize..span.end as usize) else {
            continue;
        };
        let content = content.trim();
        if let Some(rest) = content.strip_prefix("/ <reference") {
            for (attr, type_only) in [("types=", true), ("path=", false)] {
                if let Some(value) = quoted_after(rest, attr) {
                    let specifier = if type_only || value.starts_with('.') {
                        value.to_owned()
                    } else {
                        format!("./{value}")
                    };
                    module.imports.push(Import {
                        specifier,
                        pos: span.start,
                        names: Vec::new(),
                        all: false,
                        type_only: true,
                        namespace: None,
                    });
                }
            }
        }
        comment_imports(comment, content, span.end <= first, &mut module.imports);
        if let Some(at) = content.find("@jsxImportSource") {
            let value = content
                .get(at + "@jsxImportSource".len()..)
                .unwrap_or("")
                .split_whitespace()
                .next()
                .unwrap_or("");
            let value = value.trim_end_matches("*/");
            if !value.is_empty() {
                let specifier = if value.starts_with('.') {
                    format!("{value}/jsx-runtime")
                } else {
                    value.to_owned()
                };
                module.imports.push(Import {
                    specifier,
                    pos: span.start,
                    names: Vec::new(),
                    all: value.starts_with('.'),
                    type_only: false,
                    namespace: None,
                });
            }
        }
    }
}

fn quoted_after<'s>(text: &'s str, attr: &str) -> Option<&'s str> {
    let rest = text.get(text.find(attr)? + attr.len()..)?;
    let quote = rest.chars().next()?;
    if quote != '"' && quote != '\'' {
        return None;
    }
    let body = rest.get(1..)?;
    body.get(..body.find(quote)?)
}

fn has_public_tag(program: &Program<'_>, source: &str, start: u32) -> bool {
    let Some(comment) = program.comments.iter().rev().find(|c| c.span.end <= start) else {
        return false;
    };
    let between = source
        .get(comment.span.end as usize..start as usize)
        .unwrap_or("x");
    if !between.trim().is_empty() {
        return false;
    }
    let body = source
        .get(comment.span.start as usize..comment.span.end as usize)
        .unwrap_or("");
    ["@public", "@lintignore", "@knipignore"]
        .iter()
        .any(|tag| body.contains(tag))
}

fn binding_names<'a>(pattern: &'a BindingPattern<'a>) -> Vec<(String, u32)> {
    pattern
        .get_binding_identifiers()
        .into_iter()
        .map(|id| (id.name.as_str().to_owned(), id.span.start))
        .collect()
}

fn declaration_exports(
    declaration: &Declaration<'_>,
) -> Vec<(String, u32, ExportKind, Vec<Member>)> {
    match declaration {
        Declaration::VariableDeclaration(var) => var
            .declarations
            .iter()
            .flat_map(|d| binding_names(&d.id))
            .map(|(name, pos)| (name, pos, ExportKind::Variable, Vec::new()))
            .collect(),
        Declaration::FunctionDeclaration(f) => {
            f.id.iter()
                .map(|id| {
                    (
                        id.name.as_str().to_owned(),
                        id.span.start,
                        ExportKind::Function,
                        Vec::new(),
                    )
                })
                .collect()
        }
        Declaration::ClassDeclaration(c) => {
            c.id.iter()
                .map(|id| {
                    (
                        id.name.as_str().to_owned(),
                        id.span.start,
                        ExportKind::Class,
                        Vec::new(),
                    )
                })
                .collect()
        }
        Declaration::TSTypeAliasDeclaration(t) => {
            vec![(
                t.id.name.as_str().to_owned(),
                t.id.span.start,
                ExportKind::Type,
                Vec::new(),
            )]
        }
        Declaration::TSInterfaceDeclaration(t) => vec![(
            t.id.name.as_str().to_owned(),
            t.id.span.start,
            ExportKind::Interface,
            Vec::new(),
        )],
        Declaration::TSEnumDeclaration(e) => {
            let members = e
                .body
                .members
                .iter()
                .filter_map(|m| match &m.id {
                    TSEnumMemberName::Identifier(id) => Some(Member {
                        name: id.name.as_str().to_owned(),
                        pos: id.span.start,
                    }),
                    TSEnumMemberName::String(s) | TSEnumMemberName::ComputedString(s) => {
                        Some(Member {
                            name: text(s.value),
                            pos: s.span.start,
                        })
                    }
                    TSEnumMemberName::ComputedTemplateString(_) => None,
                })
                .collect();
            vec![(
                e.id.name.as_str().to_owned(),
                e.id.span.start,
                ExportKind::Enum,
                members,
            )]
        }
        Declaration::TSNamespaceDeclaration(n) => vec![(
            n.id.name.as_str().to_owned(),
            n.id.span.start,
            ExportKind::Namespace,
            Vec::new(),
        )],
        _ => Vec::new(),
    }
}

fn local_kinds(program: &Program<'_>) -> HashMap<String, (ExportKind, Vec<Member>)> {
    let mut kinds = HashMap::new();
    for statement in &program.body {
        let declaration = match statement {
            Statement::ExportDeclaration(e) => Some(&e.declaration),
            other => other.as_declaration(),
        };
        if let Some(declaration) = declaration {
            for (name, _, kind, members) in declaration_exports(declaration) {
                _ = kinds.entry(name).or_insert((kind, members));
            }
        }
    }
    kinds
}

fn import_locals(program: &Program<'_>) -> HashMap<String, (String, String, u32, bool)> {
    let mut locals = HashMap::new();
    for statement in &program.body {
        if let Statement::ImportDeclaration(import) = statement {
            let source = text(import.source.value);
            let type_only = import.import_kind == ImportOrExportKind::Type;
            for specifier in import.specifiers.iter().flatten() {
                let (local, imported) = match specifier {
                    ImportDeclarationSpecifier::ImportSpecifier(s) => {
                        (s.local.name.as_str().to_owned(), export_name(&s.imported))
                    }
                    ImportDeclarationSpecifier::ImportDefaultSpecifier(s) => {
                        (s.local.name.as_str().to_owned(), "default".to_owned())
                    }
                    ImportDeclarationSpecifier::ImportNamespaceSpecifier(s) => {
                        (s.local.name.as_str().to_owned(), "*".to_owned())
                    }
                };
                drop(locals.insert(
                    local,
                    (
                        source.clone(),
                        imported,
                        import.source.span.start,
                        type_only,
                    ),
                ));
            }
        }
    }
    locals
}

fn binding_for(local: &str, imported: String, uses: &HashMap<&str, Usage>) -> Binding {
    let members = match uses.get(local) {
        Some(usage) if usage.whole => None,
        Some(usage) => Some(usage.members.clone()),
        None => Some(BTreeSet::new()),
    };
    Binding {
        name: imported,
        members,
    }
}

#[expect(clippy::too_many_lines, reason = "one pass over the module items")]
fn declarations(
    program: &Program<'_>,
    source: &str,
    module: &mut Module,
    uses: &HashMap<&str, Usage>,
) {
    let kinds = local_kinds(program);
    let imported = import_locals(program);
    let mut seen = BTreeSet::new();
    let mut push = |module: &mut Module, export: Export| {
        if seen.insert(export.name.clone()) {
            module.exports.push(export);
        }
    };
    for statement in &program.body {
        match statement {
            Statement::ImportDeclaration(import) => {
                let mut entry = Import {
                    specifier: text(import.source.value),
                    pos: import.source.span.start,
                    names: Vec::new(),
                    all: false,
                    type_only: import.import_kind == ImportOrExportKind::Type,
                    namespace: None,
                };
                for specifier in import.specifiers.iter().flatten() {
                    match specifier {
                        ImportDeclarationSpecifier::ImportSpecifier(s) => entry.names.push(
                            binding_for(s.local.name.as_str(), export_name(&s.imported), uses),
                        ),
                        ImportDeclarationSpecifier::ImportDefaultSpecifier(s) => {
                            entry.names.push(binding_for(
                                s.local.name.as_str(),
                                "default".to_owned(),
                                uses,
                            ));
                        }
                        ImportDeclarationSpecifier::ImportNamespaceSpecifier(s) => {
                            entry.namespace = Some(s.local.name.as_str().to_owned());
                            match uses.get(s.local.name.as_str()) {
                                Some(usage) if !usage.whole => {
                                    for member in &usage.members {
                                        entry.names.push(Binding {
                                            name: member.clone(),
                                            members: None,
                                        });
                                    }
                                }
                                Some(_) => entry.all = true,
                                None => {}
                            }
                        }
                    }
                }
                module.imports.push(entry);
            }
            Statement::ExportDeclaration(export) => {
                let public = has_public_tag(program, source, export.span.start);
                let fix = Some((export.span.start, export.declaration.span().start));
                for (name, pos, kind, members) in declaration_exports(&export.declaration) {
                    push(
                        module,
                        Export {
                            local: Some(name.clone()),
                            name,
                            kind,
                            pos,
                            members,
                            public,
                            fix,
                        },
                    );
                }
            }
            Statement::ExportNamedDeclaration(export) => {
                let public = has_public_tag(program, source, export.span.start);
                for specifier in &export.specifiers {
                    let local = export_name(&specifier.local);
                    let exported = export_name(&specifier.exported);
                    if let Some((from, name, pos, _)) = imported.get(&local) {
                        let kind = if name == "*" {
                            ReExportKind::Namespace { exported }
                        } else {
                            ReExportKind::Named {
                                imported: name.clone(),
                                exported,
                            }
                        };
                        module.reexports.push(ReExport {
                            specifier: from.clone(),
                            pos: *pos,
                            at: specifier.exported.span().start,
                            typed: specifier.export_kind == ImportOrExportKind::Type
                                || export.export_kind == ImportOrExportKind::Type,
                            kind,
                        });
                        continue;
                    }
                    let (kind, members) = kinds
                        .get(&local)
                        .cloned()
                        .unwrap_or((ExportKind::Unknown, Vec::new()));
                    let kind = if specifier.export_kind == ImportOrExportKind::Type
                        && kind == ExportKind::Unknown
                    {
                        ExportKind::Type
                    } else {
                        kind
                    };
                    push(
                        module,
                        Export {
                            name: exported,
                            local: Some(local),
                            kind,
                            pos: specifier.exported.span().start,
                            members,
                            public,
                            fix: Some((specifier.span.start, specifier.span.end)),
                        },
                    );
                }
            }
            Statement::ExportFromDeclaration(export) => {
                let from = text(export.source.value);
                for specifier in &export.specifiers {
                    module.reexports.push(ReExport {
                        specifier: from.clone(),
                        pos: export.source.span.start,
                        at: specifier.exported.span().start,
                        typed: specifier.export_kind == ImportOrExportKind::Type
                            || export.export_kind == ImportOrExportKind::Type,
                        kind: ReExportKind::Named {
                            imported: export_name(&specifier.local),
                            exported: export_name(&specifier.exported),
                        },
                    });
                }
            }
            Statement::ExportAllDeclaration(export) => {
                module.reexports.push(ReExport {
                    specifier: text(export.source.value),
                    pos: export.source.span.start,
                    at: export
                        .exported
                        .as_ref()
                        .map_or(export.source.span.start, |n| n.span().start),
                    typed: export.export_kind == ImportOrExportKind::Type,
                    kind: export.exported.as_ref().map_or(ReExportKind::Star, |name| {
                        ReExportKind::Namespace {
                            exported: export_name(name),
                        }
                    }),
                });
            }
            Statement::ExportDefaultDeclaration(export) => {
                let public = has_public_tag(program, source, export.span.start);
                let (kind, pos, local) = match &export.declaration {
                    ExportDefaultDeclarationKind::FunctionDeclaration(f) => (
                        ExportKind::Function,
                        f.id.as_ref().map_or(f.span.start, |id| id.span.start),
                        f.name().map(|n| n.as_str().to_owned()),
                    ),
                    ExportDefaultDeclarationKind::ClassDeclaration(c) => (
                        ExportKind::Class,
                        c.id.as_ref().map_or(c.span.start, |id| id.span.start),
                        c.id.as_ref().map(|id| id.name.as_str().to_owned()),
                    ),
                    ExportDefaultDeclarationKind::TSInterfaceDeclaration(i) => (
                        ExportKind::Interface,
                        i.id.span.start,
                        Some(i.id.name.as_str().to_owned()),
                    ),
                    other => {
                        let expression = other.to_expression();
                        let span = expression.span();
                        match expression.get_inner_expression() {
                            Expression::Identifier(id) => {
                                let name = id.name.as_str().to_owned();
                                if let Some((from, imported_name, pos, _)) = imported.get(&name) {
                                    module.reexports.push(ReExport {
                                        specifier: from.clone(),
                                        pos: *pos,
                                        at: span.start,
                                        typed: false,
                                        kind: if imported_name == "*" {
                                            ReExportKind::Namespace {
                                                exported: "default".to_owned(),
                                            }
                                        } else {
                                            ReExportKind::Named {
                                                imported: imported_name.clone(),
                                                exported: "default".to_owned(),
                                            }
                                        },
                                    });
                                    continue;
                                }
                                let kind = kinds.get(&name).map_or(ExportKind::Variable, |k| k.0);
                                (kind, span.start, Some(name))
                            }
                            _ => (ExportKind::Unknown, span.start, None),
                        }
                    }
                };
                let members = local
                    .as_ref()
                    .and_then(|l| kinds.get(l))
                    .map_or_default(|k| k.1.clone());
                push(
                    module,
                    Export {
                        name: "default".to_owned(),
                        local,
                        kind,
                        pos,
                        members,
                        public,
                        fix: None,
                    },
                );
            }
            Statement::TSExportAssignment(assign) => {
                if let Expression::Identifier(id) = assign.expression.get_inner_expression() {
                    let name = id.name.as_str().to_owned();
                    let (kind, members) = kinds
                        .get(&name)
                        .cloned()
                        .unwrap_or((ExportKind::Unknown, Vec::new()));
                    push(
                        module,
                        Export {
                            name: "default".to_owned(),
                            local: Some(name),
                            kind,
                            pos: id.span.start,
                            members,
                            public: true,
                            fix: None,
                        },
                    );
                }
            }
            Statement::TSImportEqualsDeclaration(decl) => {
                if let TSModuleReference::ExternalModuleReference(external) = &decl.module_reference
                {
                    module.imports.push(Import {
                        specifier: text(external.expression.value),
                        pos: external.expression.span.start,
                        names: Vec::new(),
                        all: true,
                        type_only: decl.import_kind == ImportOrExportKind::Type,
                        namespace: None,
                    });
                }
            }
            Statement::ExpressionStatement(stmt) => {
                for (name, pos) in commonjs_exports(&stmt.expression) {
                    push(
                        module,
                        Export {
                            local: None,
                            name,
                            kind: ExportKind::Unknown,
                            pos,
                            members: Vec::new(),
                            public: false,
                            fix: None,
                        },
                    );
                }
            }
            _ => {}
        }
    }
}

fn is_module_exports(expression: &Expression<'_>) -> bool {
    matches!(expression, Expression::StaticMemberExpression(m)
        if m.property.name == "exports" && m.object.is_specific_id("module"))
}

fn commonjs_exports(expression: &Expression<'_>) -> Vec<(String, u32)> {
    let Expression::AssignmentExpression(assign) = expression else {
        return Vec::new();
    };
    let Some(target) = assign.left.as_simple_assignment_target() else {
        return Vec::new();
    };
    let Some(member) = target.as_member_expression() else {
        return Vec::new();
    };
    if let oxc_ast::ast::MemberExpression::StaticMemberExpression(member) = member {
        if member.property.name == "exports" && member.object.is_specific_id("module") {
            if let Expression::ObjectExpression(object) = assign.right.get_inner_expression() {
                return object
                    .properties
                    .iter()
                    .filter_map(|p| match p {
                        ObjectPropertyKind::ObjectProperty(p) => p
                            .key
                            .static_name()
                            .and_then(|n| n.as_str().map(str::to_owned))
                            .map(|n| (n, p.key.span().start)),
                        _ => None,
                    })
                    .collect();
            }
            return Vec::new();
        }
        if member.object.is_specific_id("exports") || is_module_exports(&member.object) {
            return vec![(
                member.property.name.as_str().to_owned(),
                member.property.span.start,
            )];
        }
    }
    Vec::new()
}

use oxc_span::GetSpan as _;

#[derive(Debug)]
struct Collector<'a> {
    uses: HashMap<&'a str, Usage>,
    urls: Vec<(u32, String)>,
    imports: Vec<Import>,
    globs: Vec<ImportGlob>,
    strings: Vec<String>,
    inputs: Vec<Input>,
    folders: Vec<String>,
    joined: bool,
    patterns: Vec<String>,
    keys: Vec<String>,
    collect_strings: bool,
}

const ENTRY_KEYS: &[&str] = &[
    "entry",
    "entries",
    "entryPoints",
    "input",
    "specPattern",
    "specs",
    "stories",
    "testMatch",
];

const ENTRY_MAPS: &[&str] = &["entry", "entries", "entryPoints", "input"];

const TEST_RUNNERS: &[&str] = &["test", "benchmark", "typecheck"];

const FOREIGN_KEYS: &[&str] = &[
    "coverage",
    "exclude",
    "external",
    "ignore",
    "ignorePatterns",
    "ignores",
    "module",
    "optimizeDeps",
    "plugins",
    "rules",
];

const EXCLUDING_KEYS: &[&str] = &[
    "collectCoverageFrom",
    "coverage",
    "coveragePathIgnorePatterns",
    "coverageThreshold",
    "exclude",
    "excludeFiles",
    "excludedFiles",
    "forceCoverageMatch",
    "ignore",
    "ignoreFiles",
    "ignorePatterns",
    "ignores",
    "modulePathIgnorePatterns",
    "paths",
    "paths-ignore",
    "testPathIgnorePatterns",
    "transformIgnorePatterns",
    "watchPathIgnorePatterns",
];

pub(crate) fn leaves_out(key: &str) -> bool {
    EXCLUDING_KEYS.contains(&key)
}

fn names_entries(keys: &[String]) -> bool {
    let has = |list: &[&str], key: &String| list.contains(&key.as_str());
    if keys.iter().any(|key| has(FOREIGN_KEYS, key)) {
        return false;
    }
    match keys {
        [.., parent, last] => {
            has(ENTRY_KEYS, last)
                || has(ENTRY_MAPS, parent)
                || (last == "include" && has(TEST_RUNNERS, parent))
        }
        [last] => has(ENTRY_KEYS, last),
        [] => false,
    }
}

fn import_glob(call: &oxc_ast::ast::CallExpression<'_>) -> Option<ImportGlob> {
    let Expression::StaticMemberExpression(member) = &call.callee else {
        return None;
    };
    let argument = |index: usize| call.arguments.get(index).and_then(Argument::as_expression);
    let named = |expression: &Expression<'_>| literal_specifier(expression).map(|(name, _)| name);
    let first = argument(0)?;
    match member.property.name.as_str() {
        "glob" | "globEager" if matches!(member.object, Expression::ImportMeta(_)) => {
            let patterns = match first {
                Expression::ArrayExpression(list) => list
                    .elements
                    .iter()
                    .filter_map(|item| item.as_expression().and_then(named))
                    .collect(),
                pattern => vec![named(pattern)?],
            };
            Some(ImportGlob {
                patterns,
                ..ImportGlob::default()
            })
        }
        "context" if member.object.is_specific_id("require") => {
            let deep =
                !matches!(argument(1), Some(Expression::BooleanLiteral(deep)) if !deep.value);
            let filter = match argument(2) {
                Some(Expression::RegExpLiteral(filter)) => {
                    let case = if filter.regex.flags.contains(RegExpFlags::I) {
                        "(?i)"
                    } else {
                        ""
                    };
                    Some(format!("{case}{}", filter.regex.pattern.text))
                }
                _ => None,
            };
            Some(ImportGlob {
                folder: named(first)?.rsplit('!').next().map(str::to_owned),
                patterns: vec![if deep { "**/*" } else { "*" }.to_owned()],
                filter,
            })
        }
        _ => None,
    }
}

fn literal_specifier(expression: &Expression<'_>) -> Option<(String, u32)> {
    match expression {
        Expression::StringLiteral(s) => Some((text(s.value), s.span.start)),
        Expression::TemplateLiteral(t) if t.expressions.is_empty() => t
            .quasis
            .first()
            .and_then(|q| q.value.cooked.map(text))
            .map(|value| (value, t.span.start)),
        _ => None,
    }
}

fn module_call(expression: &Expression<'_>) -> Option<(String, u32)> {
    let expression = match expression.get_inner_expression() {
        Expression::AwaitExpression(a) => a.argument.get_inner_expression(),
        other => other,
    };
    match expression {
        Expression::ImportExpression(import) => literal_specifier(&import.source),
        Expression::CallExpression(call) if call.callee.is_specific_id("require") => call
            .arguments
            .first()
            .and_then(Argument::as_expression)
            .and_then(literal_specifier),
        _ => None,
    }
}

impl<'a> Collector<'a> {
    fn usage(&mut self, name: &'a str) -> &mut Usage {
        self.uses.entry(name).or_default()
    }

    fn side_effect(&mut self, specifier: String, pos: u32, all: bool) {
        self.imports.push(Import {
            specifier,
            pos,
            names: Vec::new(),
            all,
            type_only: false,
            namespace: None,
        });
    }

    fn input(&mut self, value: &str) {
        if self.joined {
            return;
        }
        if value.contains('*') && names_entries(&self.keys) {
            self.patterns.push(value.to_owned());
        }
        if !self.keys.iter().any(|key| leaves_out(key)) {
            self.inputs.push(Input {
                text: value.to_owned(),
                in_files: self.keys.iter().any(|key| key == "files"),
            });
        }
    }

    fn plugin_keys(&mut self, it: &oxc_ast::ast::ObjectProperty<'a>) {
        if self.collect_strings
            && it.key.static_name().is_some_and(|name| name == "plugins")
            && let Expression::ObjectExpression(object) = it.value.get_inner_expression()
        {
            self.strings
                .extend(object.properties.iter().filter_map(|property| {
                    let ObjectPropertyKind::ObjectProperty(p) = property else {
                        return None;
                    };
                    p.key
                        .static_name()
                        .and_then(|name| name.as_str().map(str::to_owned))
                }));
        }
    }
}

impl<'a> Visit<'a> for Collector<'a> {
    fn visit_identifier_reference(&mut self, it: &oxc_ast::ast::IdentifierReference<'a>) {
        self.usage(it.name.as_str()).whole = true;
    }

    fn visit_static_member_expression(&mut self, it: &StaticMemberExpression<'a>) {
        if let Expression::Identifier(id) = &it.object {
            let property = it.property.name.as_str().to_owned();
            _ = self.usage(id.name.as_str()).members.insert(property);
        } else if matches!(
            it.object.get_inner_expression(),
            Expression::AwaitExpression(_)
        ) && let Some((specifier, pos)) = module_call(&it.object)
        {
            self.imports.push(Import {
                specifier,
                pos,
                names: vec![Binding {
                    name: it.property.name.as_str().to_owned(),
                    members: None,
                }],
                all: false,
                type_only: false,
                namespace: None,
            });
        } else {
            walk::walk_static_member_expression(self, it);
        }
    }

    fn visit_ts_qualified_name(&mut self, it: &TSQualifiedName<'a>) {
        if let TSTypeName::IdentifierReference(id) = &it.left {
            let property = it.right.name.as_str().to_owned();
            _ = self.usage(id.name.as_str()).members.insert(property);
        } else {
            walk::walk_ts_qualified_name(self, it);
        }
    }

    fn visit_ts_type_name(&mut self, it: &TSTypeName<'a>) {
        if let TSTypeName::IdentifierReference(id) = it {
            self.usage(id.name.as_str()).typed = true;
        } else {
            walk::walk_ts_type_name(self, it);
        }
    }

    fn visit_ts_type_query(&mut self, it: &TSTypeQuery<'a>) {
        if let TSTypeQueryExprName::IdentifierReference(id) = &it.expr_name {
            self.usage(id.name.as_str()).whole = true;
        }
        walk::walk_ts_type_query(self, it);
    }

    fn visit_jsx_member_expression(&mut self, it: &JSXMemberExpression<'a>) {
        if let JSXMemberExpressionObject::IdentifierReference(id) = &it.object {
            let property = it.property.name.as_str().to_owned();
            _ = self.usage(id.name.as_str()).members.insert(property);
        } else {
            walk::walk_jsx_member_expression(self, it);
        }
    }

    fn visit_export_named_declaration(&mut self, _it: &oxc_ast::ast::ExportNamedDeclaration<'a>) {}

    fn visit_variable_declarator(&mut self, it: &VariableDeclarator<'a>) {
        if let (Some(init), BindingPattern::ObjectPattern(pattern)) = (&it.init, &it.id)
            && pattern.rest.is_none()
            && let Some((specifier, pos)) = module_call(init)
        {
            let names: Option<Vec<Binding>> = pattern
                .properties
                .iter()
                .map(|p| {
                    p.key
                        .static_name()
                        .and_then(|n| n.as_str().map(str::to_owned))
                        .map(|name| Binding {
                            name,
                            members: None,
                        })
                })
                .collect();
            if let Some(names) = names {
                self.imports.push(Import {
                    specifier,
                    pos,
                    names,
                    all: false,
                    type_only: false,
                    namespace: None,
                });
                self.visit_binding_pattern(&it.id);
                return;
            }
        }
        walk::walk_variable_declarator(self, it);
    }

    fn visit_import_expression(&mut self, it: &oxc_ast::ast::ImportExpression<'a>) {
        if let Some((specifier, pos)) = literal_specifier(&it.source) {
            self.side_effect(specifier, pos, true);
        }
        walk::walk_import_expression(self, it);
    }

    fn visit_call_expression(&mut self, it: &oxc_ast::ast::CallExpression<'a>) {
        self.globs.extend(import_glob(it));
        let first = it
            .arguments
            .first()
            .and_then(Argument::as_expression)
            .and_then(literal_specifier);
        if let Some((specifier, pos)) = first {
            if it.callee.is_specific_id("require") {
                self.side_effect(specifier, pos, true);
            } else if let Expression::StaticMemberExpression(member) = &it.callee {
                let object = &member.object;
                let property = member.property.name.as_str();
                let resolve = property == "resolve"
                    && (object.is_specific_id("require")
                        || matches!(object, Expression::ImportMeta(_)));
                let mock = matches!(property, "requireActual" | "importActual")
                    && (object.is_specific_id("vi") || object.is_specific_id("jest"));
                if resolve || mock {
                    self.side_effect(specifier, pos, mock);
                }
            }
        }
        let path = (self.collect_strings && !self.joined && joins_paths(it))
            .then(|| {
                let parts = it.arguments.iter().filter_map(Argument::as_expression);
                let parts: Vec<String> = parts
                    .filter(|part| is_path_part(part))
                    .filter_map(|part| named_path(part, &Texts::new()))
                    .collect();
                (!parts.is_empty()).then(|| parts.join("/"))
            })
            .flatten();
        if let Some(path) = path {
            self.input(&path);
            self.visit_expression(&it.callee);
            for argument in &it.arguments {
                self.joined = argument.as_expression().is_some_and(is_path_part);
                self.visit_argument(argument);
                self.joined = false;
            }
        } else {
            walk::walk_call_expression(self, it);
        }
    }

    fn visit_object_expression(&mut self, it: &oxc_ast::ast::ObjectExpression<'a>) {
        if self.collect_strings && self.keys.last().is_some_and(|key| key == "stories") {
            let fields = properties(it);
            let field = |name: &str| {
                fields
                    .iter()
                    .find(|(key, _)| key == name)
                    .and_then(|(_, value)| named_path(value, &Texts::new()))
            };
            if let Some(folder) = field("directory") {
                let files = field("files")
                    .unwrap_or_else(|| "**/*.@(mdx|stories.@(js|jsx|mjs|ts|tsx))".to_owned());
                self.patterns
                    .push(format!("{}/{files}", folder.trim_end_matches('/')));
            }
        }
        walk::walk_object_expression(self, it);
    }

    fn visit_new_expression(&mut self, it: &oxc_ast::ast::NewExpression<'a>) {
        if it.callee.is_specific_id("URL")
            && let [file, base] = it.arguments.as_slice()
            && let Some((file, pos)) = file.as_expression().and_then(literal_specifier)
            && let Some(Expression::StaticMemberExpression(base)) = base.as_expression()
            && matches!(base.object, Expression::ImportMeta(_))
            && base.property.name == "url"
        {
            self.urls.push((pos, file));
        }
        walk::walk_new_expression(self, it);
    }

    fn visit_ts_import_type(&mut self, it: &oxc_ast::ast::TSImportType<'a>) {
        let names = it
            .qualifier
            .as_ref()
            .map(|q| match q {
                oxc_ast::ast::TSImportTypeQualifier::Identifier(id) => id.name.as_str().to_owned(),
                oxc_ast::ast::TSImportTypeQualifier::QualifiedName(q) => {
                    let mut left = &q.left;
                    loop {
                        match left {
                            oxc_ast::ast::TSImportTypeQualifier::Identifier(id) => {
                                break id.name.as_str().to_owned();
                            }
                            oxc_ast::ast::TSImportTypeQualifier::QualifiedName(inner) => {
                                left = &inner.left;
                            }
                        }
                    }
                }
            })
            .map(|name| Binding {
                name,
                members: None,
            })
            .into_iter()
            .collect::<Vec<_>>();
        self.imports.push(Import {
            specifier: text(it.source.value),
            pos: it.source.span.start,
            all: names.is_empty(),
            names,
            type_only: true,
            namespace: None,
        });
        walk::walk_ts_import_type(self, it);
    }

    fn visit_object_property(&mut self, it: &oxc_ast::ast::ObjectProperty<'a>) {
        if !self.collect_strings {
            walk::walk_object_property(self, it);
            return;
        }
        let key = it
            .key
            .static_name()
            .and_then(|n| n.as_str().map(str::to_owned));
        self.keys.push(key.unwrap_or_default());
        self.plugin_keys(it);
        if self.keys.len() == 1
            && matches!(
                self.keys.first().map(String::as_str),
                Some("context" | "rootDir")
            )
        {
            self.folders.extend(named_path(&it.value, &Texts::new()));
        }
        walk::walk_object_property(self, it);
        drop(self.keys.pop());
    }

    fn visit_string_literal(&mut self, it: &oxc_ast::ast::StringLiteral<'a>) {
        if self.collect_strings {
            let value = text(it.value);
            self.input(&value);
            self.strings.push(value);
        }
    }

    fn visit_template_literal(&mut self, it: &oxc_ast::ast::TemplateLiteral<'a>) {
        if self.collect_strings {
            for quasi in &it.quasis {
                if let Some(cooked) = quasi.value.cooked {
                    let value = text(cooked);
                    self.input(value.trim_start_matches('/'));
                    self.strings.push(value);
                }
            }
        }
        walk::walk_template_literal(self, it);
    }
}

fn named_value<'e, 'a>(
    declared: &'e VariableDeclarator<'a>,
) -> Option<(&'e str, &'e Expression<'a>)> {
    match (&declared.id, &declared.init) {
        (BindingPattern::BindingIdentifier(id), Some(init)) => Some((id.name.as_str(), init)),
        _ => None,
    }
}

pub(crate) fn config_object(path: &Path, source: &str) -> Option<Json> {
    let allocator = Allocator::default();
    let ret = Parser::new(&allocator, source, source_type(path)).parse();
    let program = &ret.program;
    let mut constants: HashMap<&str, &Expression<'_>> = HashMap::new();
    let mut root: Option<&Expression<'_>> = None;
    for statement in &program.body {
        match statement {
            Statement::VariableDeclaration(var) => {
                constants.extend(var.declarations.iter().filter_map(named_value));
            }
            Statement::ExportDefaultDeclaration(export) => {
                if let Some(expression) = export.declaration.as_expression() {
                    root = Some(expression);
                }
            }
            Statement::ExpressionStatement(stmt) => {
                if let Expression::AssignmentExpression(assign) = &stmt.expression
                    && assign
                        .left
                        .as_simple_assignment_target()
                        .and_then(|t| t.as_member_expression())
                        .is_some_and(|m| {
                            matches!(m, oxc_ast::ast::MemberExpression::StaticMemberExpression(s)
                                if s.property.name == "exports" && s.object.is_specific_id("module"))
                        })
                {
                    root = Some(&assign.right);
                }
            }
            _ => {}
        }
    }
    let mut node = root?;
    for _ in 0..8 {
        let body = match node.get_inner_expression() {
            Expression::ArrowFunctionExpression(arrow) => match &arrow.body {
                body if body.is_expression() => None,
                body => body.as_function_body(),
            },
            Expression::FunctionExpression(function) => function.body.as_deref(),
            _ => None,
        };
        if let Some(body) = body {
            for statement in &body.statements {
                if let Statement::VariableDeclaration(var) = statement {
                    constants.extend(var.declarations.iter().filter_map(named_value));
                }
            }
            node = body
                .statements
                .iter()
                .rev()
                .find_map(|statement| match statement {
                    Statement::ReturnStatement(returned) => returned.argument.as_ref(),
                    Statement::ExpressionStatement(stmt) => match &stmt.expression {
                        Expression::CallExpression(call)
                            if matches!(&call.callee, Expression::StaticMemberExpression(member)
                                if member.property.name == "set") =>
                        {
                            Some(&stmt.expression)
                        }
                        _ => None,
                    },
                    _ => None,
                })?;
            continue;
        }
        match node.get_inner_expression() {
            Expression::CallExpression(call) => node = call.arguments.first()?.as_expression()?,
            Expression::Identifier(id) => node = constants.get(id.name.as_str())?,
            Expression::ArrowFunctionExpression(arrow) if arrow.body.is_expression() => {
                node = arrow.body.as_expression()?;
            }
            other => {
                let scope = Scope {
                    constants: &constants,
                    left: &Cell::new(CONFIG_SIZE),
                    values: HashMap::new(),
                };
                return to_json(other, &scope, 0);
            }
        }
    }
    None
}

const CONFIG_SIZE: usize = 100_000;

fn size(value: &Json) -> usize {
    match value {
        Json::Array(items) => 1 + items.iter().map(size).sum::<usize>(),
        Json::Object(map) => 1 + map.values().map(size).sum::<usize>(),
        _ => 1,
    }
}

struct Scope<'c, 'e, 'a> {
    constants: &'c HashMap<&'e str, &'e Expression<'a>>,
    left: &'c Cell<usize>,
    values: HashMap<&'e str, Option<Json>>,
}

fn to_json<'e, 'a>(
    expression: &'e Expression<'a>,
    scope: &Scope<'_, 'e, 'a>,
    depth: u8,
) -> Option<Json> {
    if depth > 32 {
        return None;
    }
    let spend = |amount: usize| {
        scope.left.set(scope.left.get().checked_sub(amount)?);
        Some(())
    };
    spend(1)?;
    match expression.get_inner_expression() {
        Expression::StringLiteral(s) => Some(Json::String(text(s.value))),
        Expression::TemplateLiteral(t) if t.expressions.is_empty() => t
            .quasis
            .first()
            .and_then(|q| q.value.cooked.map(text))
            .map(Json::String),
        Expression::TemplateLiteral(_) | Expression::BinaryExpression(_) => {
            named_path(expression, &Texts::new()).map(Json::String)
        }
        Expression::BooleanLiteral(b) => Some(Json::Bool(b.value)),
        Expression::NumericLiteral(n) => serde_json::Number::from_f64(n.value).map(Json::Number),
        Expression::NullLiteral(_) => Some(Json::Null),
        Expression::RegExpLiteral(r) => Some(Json::String(format!("/{}/", r.regex.pattern.text))),
        Expression::Identifier(id) => {
            if let Some(value) = scope.values.get(id.name.as_str()) {
                spend(value.as_ref().map_or(0, size))?;
                value.clone()
            } else {
                let value = scope.constants.get(id.name.as_str())?;
                let outer = Scope {
                    constants: scope.constants,
                    left: scope.left,
                    values: HashMap::new(),
                };
                to_json(value, &outer, depth + 1)
            }
        }
        Expression::CallExpression(call) if joins_paths(call) => {
            named_path(expression, &Texts::new()).map(Json::String)
        }
        Expression::CallExpression(call) => {
            let Expression::Identifier(id) = call.callee.get_inner_expression() else {
                return None;
            };
            let Expression::ArrowFunctionExpression(arrow) = scope
                .constants
                .get(id.name.as_str())?
                .get_inner_expression()
            else {
                return None;
            };
            let mut inner = Scope {
                constants: scope.constants,
                left: scope.left,
                values: HashMap::new(),
            };
            for (at, param) in arrow.params.items.iter().enumerate() {
                if let BindingPattern::BindingIdentifier(id) = &param.pattern {
                    let given = call.arguments.get(at).and_then(|a| a.as_expression());
                    let value = match (given, param.initializer.as_deref()) {
                        (Some(given), _) => to_json(given, scope, depth + 1),
                        (None, Some(default)) => to_json(default, &inner, depth + 1),
                        (None, None) => None,
                    };
                    drop(inner.values.insert(id.name.as_str(), value));
                }
            }
            to_json(arrow.body.as_expression()?, &inner, depth + 1)
        }
        Expression::ArrayExpression(array) => Some(Json::Array(
            array
                .elements
                .iter()
                .filter_map(|e| e.as_expression().and_then(|e| to_json(e, scope, depth + 1)))
                .collect(),
        )),
        Expression::ObjectExpression(object) => {
            let mut map = serde_json::Map::new();
            for property in &object.properties {
                match property {
                    ObjectPropertyKind::ObjectProperty(p) => {
                        let key = match &p.key {
                            PropertyKey::StaticIdentifier(id) => Some(id.name.as_str().to_owned()),
                            other => other
                                .static_name()
                                .and_then(|n| n.as_str().map(str::to_owned)),
                        };
                        if let (Some(key), Some(value)) = (key, to_json(&p.value, scope, depth + 1))
                        {
                            drop(map.insert(key, value));
                        }
                    }
                    ObjectPropertyKind::SpreadProperty(spread) => {
                        if let Some(Json::Object(inner)) =
                            to_json(&spread.argument, scope, depth + 1)
                        {
                            map.extend(inner);
                        }
                    }
                    ObjectPropertyKind::MethodProperty(_) => {}
                }
            }
            Some(Json::Object(map))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn module(source: &str) -> Module {
        parse(Path::new("x.ts"), source, false)
    }

    #[test]
    fn exports_and_imports() {
        let m = module(
            "import { a, E } from './a';\nimport * as ns from './ns';\nexport const x = a(E.One, ns.two);\nexport type T = 1;\nexport enum K { A, B }\nexport { y as z } from './y';\nexport * from './star';\n",
        );
        let names: Vec<_> = m.exports.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["x", "T", "K"], "exports");
        let first = m.imports.first().map_or_default(|i| i.names.clone());
        assert_eq!(first.len(), 2, "two bindings");
        let e = first
            .iter()
            .find(|b| b.name == "E")
            .and_then(|b| b.members.clone());
        assert_eq!(
            e,
            Some(BTreeSet::from(["One".to_owned()])),
            "enum member use"
        );
        let ns: Vec<_> = m
            .imports
            .get(1)
            .map_or_default(|i| i.names.iter().map(|b| b.name.clone()).collect());
        assert_eq!(ns, ["two"], "namespace member");
        assert_eq!(m.reexports.len(), 2, "reexports");
    }

    #[test]
    fn config_objects() {
        let json = config_object(
            Path::new("knip.ts"),
            "import type { KnipConfig } from 'knip';\nconst config: KnipConfig = { entry: ['a.ts'], ignore: [`b/**`] };\nexport default config;\n",
        );
        assert_eq!(
            json,
            Some(serde_json::json!({"entry": ["a.ts"], "ignore": ["b/**"]})),
            "static config"
        );
    }

    #[test]
    fn script_blocks_keep_offsets() {
        let source = "<template><A/></template>\n<script setup lang=\"ts\">\nimport A from './A.vue'\n</script>\n";
        let m = parse(Path::new("x.vue"), source, false);
        assert_eq!(
            m.imports.first().map(|i| i.specifier.as_str()),
            Some("./A.vue"),
            "vue import"
        );
        assert_eq!(
            m.imports.first().map(|i| m.line_col(i.pos).0),
            Some(3),
            "line kept"
        );
    }
}
