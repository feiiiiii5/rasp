#![expect(
    clippy::excessive_nesting,
    reason = "AST, glob and graph walks mirror nested node shapes"
)]

use std::collections::{BTreeSet, HashMap};
use std::path::Path;

use oxc_allocator::Allocator;
use oxc_ast::ast::{
    Argument, BindingPattern, Declaration, ExportDefaultDeclarationKind, Expression,
    ImportDeclarationSpecifier, ImportOrExportKind, JSXMemberExpression, JSXMemberExpressionObject,
    ModuleExportName, ObjectPropertyKind, Program, PropertyKey, RegExpFlags, Statement,
    StaticMemberExpression, TSEnumMemberName, TSModuleReference, TSQualifiedName, TSTypeName,
    TSTypeQuery, TSTypeQueryExprName, VariableDeclarator,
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

#[derive(Debug, Default)]
pub(crate) struct Module {
    pub(crate) imports: Vec<Import>,
    pub(crate) globs: Vec<ImportGlob>,
    pub(crate) exports: Vec<Export>,
    pub(crate) reexports: Vec<ReExport>,
    pub(crate) strings: Vec<String>,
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
    "js", "mjs", "cjs", "jsx", "ts", "tsx", "mts", "cts", "vue", "svelte", "astro", "mdx",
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

fn script_blocks(source: &str) -> Vec<(usize, usize)> {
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

pub(crate) fn script_source(path: &Path, source: &str) -> String {
    match path.extension().and_then(|e| e.to_str()) {
        Some("vue" | "svelte") => blank(source, &script_blocks(source)),
        Some("astro") => {
            let mut keep = script_blocks(source);
            keep.extend(frontmatter(source));
            blank(source, &keep)
        }
        Some("mdx") => blank(source, &mdx_blocks(source)),
        _ => source.to_owned(),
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
        imports: Vec::new(),
        globs: Vec::new(),
        strings: Vec::new(),
        collect_strings: strings,
    };
    collector.visit_program(program);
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
    module.strings = collector.strings;
    if path
        .extension()
        .is_some_and(|ext| ext == "svelte" || ext == "mdx")
    {
        module.exports.clear();
    }
    module.local = collector
        .uses
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v))
        .collect();
    module
}

fn references(program: &Program<'_>, source: &str, module: &mut Module) {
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
        if let Some(at) = content.find("@jsxImportSource") {
            let value = content
                .get(at + "@jsxImportSource".len()..)
                .unwrap_or("")
                .split_whitespace()
                .next()
                .unwrap_or("");
            if !value.is_empty() {
                module.imports.push(Import {
                    specifier: value.trim_end_matches("*/").to_owned(),
                    pos: span.start,
                    names: Vec::new(),
                    all: false,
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
    imports: Vec<Import>,
    globs: Vec<ImportGlob>,
    strings: Vec<String>,
    collect_strings: bool,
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
        walk::walk_call_expression(self, it);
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

    fn visit_string_literal(&mut self, it: &oxc_ast::ast::StringLiteral<'a>) {
        if self.collect_strings {
            self.strings.push(text(it.value));
        }
    }

    fn visit_template_literal(&mut self, it: &oxc_ast::ast::TemplateLiteral<'a>) {
        if self.collect_strings {
            for quasi in &it.quasis {
                if let Some(cooked) = quasi.value.cooked {
                    self.strings.push(text(cooked));
                }
            }
        }
        walk::walk_template_literal(self, it);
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
                for d in &var.declarations {
                    if let (BindingPattern::BindingIdentifier(id), Some(init)) = (&d.id, &d.init) {
                        _ = constants.insert(id.name.as_str(), init);
                    }
                }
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
        match node.get_inner_expression() {
            Expression::CallExpression(call) => node = call.arguments.first()?.as_expression()?,
            Expression::Identifier(id) => node = constants.get(id.name.as_str())?,
            Expression::ArrowFunctionExpression(arrow) if arrow.body.is_expression() => {
                node = arrow.body.as_expression()?;
            }
            other => return to_json(other, &constants, 0),
        }
    }
    None
}

fn to_json(
    expression: &Expression<'_>,
    constants: &HashMap<&str, &Expression<'_>>,
    depth: u8,
) -> Option<Json> {
    if depth > 32 {
        return None;
    }
    match expression.get_inner_expression() {
        Expression::StringLiteral(s) => Some(Json::String(text(s.value))),
        Expression::TemplateLiteral(t) if t.expressions.is_empty() => t
            .quasis
            .first()
            .and_then(|q| q.value.cooked.map(text))
            .map(Json::String),
        Expression::BooleanLiteral(b) => Some(Json::Bool(b.value)),
        Expression::NumericLiteral(n) => serde_json::Number::from_f64(n.value).map(Json::Number),
        Expression::NullLiteral(_) => Some(Json::Null),
        Expression::RegExpLiteral(r) => Some(Json::String(format!("/{}/", r.regex.pattern.text))),
        Expression::Identifier(id) => constants
            .get(id.name.as_str())
            .and_then(|e| to_json(e, constants, depth + 1)),
        Expression::ArrayExpression(array) => Some(Json::Array(
            array
                .elements
                .iter()
                .filter_map(|e| {
                    e.as_expression()
                        .and_then(|e| to_json(e, constants, depth + 1))
                })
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
                        if let (Some(key), Some(value)) =
                            (key, to_json(&p.value, constants, depth + 1))
                        {
                            drop(map.insert(key, value));
                        }
                    }
                    ObjectPropertyKind::SpreadProperty(spread) => {
                        if let Some(Json::Object(inner)) =
                            to_json(&spread.argument, constants, depth + 1)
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
