use std::path::{Path, PathBuf};

use oxc_allocator::Allocator;
use oxc_ast::ast::{
    Argument, BindingPattern, ExportDefaultDeclarationKind, Expression, ObjectExpression,
    ObjectPropertyKind, Program, Statement,
};
use oxc_parser::Parser;
use oxc_span::SourceType;
use serde_json::Value;

use super::options::AstroCompressHtml;

const CONFIG_FILES: &[&str] = &[
    "astro.config.mjs",
    "astro.config.js",
    "astro.config.ts",
    "astro.config.mts",
    "astro.config.cjs",
    "astro.config.cts",
];

const DEPENDENCY_TABLES: &[&str] = &["dependencies", "devDependencies", "peerDependencies"];

pub(super) fn compress_html(dir: &Path) -> Option<AstroCompressHtml> {
    CONFIG_FILES
        .iter()
        .find_map(|name| configured(&dir.join(name)))
        .or_else(|| Some(default_of_version(&requirement(dir)?)))
}

fn configured(path: &Path) -> Option<AstroCompressHtml> {
    let text = std::fs::read_to_string(path).ok()?;
    let allocator = Allocator::default();
    let source_type = SourceType::from_path(path).ok()?;
    let program = Parser::new(&allocator, &text, source_type).parse().program;
    let value = default_export(&program)
        .and_then(|config| config_object(&program, config))
        .and_then(|config| property(config, "compressHTML"))?;
    match value.get_inner_expression() {
        Expression::BooleanLiteral(literal) if literal.value => Some(AstroCompressHtml::Html),
        Expression::BooleanLiteral(_) => Some(AstroCompressHtml::None),
        Expression::StringLiteral(literal) if literal.value == "jsx" => {
            Some(AstroCompressHtml::Jsx)
        }
        _ => None,
    }
}

fn default_export<'s, 'a>(program: &'s Program<'a>) -> Option<&'s Expression<'a>> {
    program.body.iter().find_map(|statement| match statement {
        Statement::ExportDefaultDeclaration(export) => match &export.declaration {
            ExportDefaultDeclarationKind::TSInterfaceDeclaration(_) => None,
            declaration => declaration.as_expression(),
        },
        Statement::ExpressionStatement(statement) => match &statement.expression {
            Expression::AssignmentExpression(assignment)
                if assignment
                    .left
                    .as_member_expression()
                    .is_some_and(|left| left.is_specific_member_access("module", "exports")) =>
            {
                Some(&assignment.right)
            }
            _ => None,
        },
        _ => None,
    })
}

fn config_object<'s, 'a>(
    program: &'s Program<'a>,
    config: &'s Expression<'a>,
) -> Option<&'s ObjectExpression<'a>> {
    let mut config = config.get_inner_expression();
    if let Expression::Identifier(name) = config {
        config = constant(program, name.name.as_str())?.get_inner_expression();
    }
    if let Expression::CallExpression(call) = config {
        config = call
            .arguments
            .first()
            .and_then(Argument::as_expression)?
            .get_inner_expression();
    }
    match config {
        Expression::ObjectExpression(object) => Some(object),
        _ => None,
    }
}

fn constant<'s, 'a>(program: &'s Program<'a>, name: &str) -> Option<&'s Expression<'a>> {
    program
        .body
        .iter()
        .filter_map(|statement| match statement {
            Statement::VariableDeclaration(declaration) => Some(declaration),
            _ => None,
        })
        .flat_map(|declaration| &declaration.declarations)
        .find_map(|declarator| match &declarator.id {
            BindingPattern::BindingIdentifier(id) if id.name == name => declarator.init.as_ref(),
            _ => None,
        })
}

fn property<'s, 'a>(object: &'s ObjectExpression<'a>, name: &str) -> Option<&'s Expression<'a>> {
    object
        .properties
        .iter()
        .find_map(|property| match property {
            ObjectPropertyKind::ObjectProperty(property)
                if property.key.static_name().is_some_and(|key| key == name) =>
            {
                Some(&property.value)
            }
            _ => None,
        })
}

fn requirement(dir: &Path) -> Option<String> {
    let manifest = read_json(&dir.join("package.json"))?;
    let wanted = DEPENDENCY_TABLES
        .iter()
        .find_map(|table| manifest.get(table)?.get("astro")?.as_str())?;
    wanted.strip_prefix("catalog:").map_or_else(
        || Some(wanted.to_owned()),
        |catalog| {
            Some(
                dir.ancestors()
                    .find_map(|root| catalog_entry(root, catalog))
                    .unwrap_or_default(),
            )
        },
    )
}

fn catalog_entry(root: &Path, catalog: &str) -> Option<String> {
    let workspace = read_yaml(&root.join("pnpm-workspace.yaml"));
    let manifest = read_json(&root.join("package.json"));
    [
        workspace.as_ref(),
        manifest.as_ref(),
        manifest.as_ref().and_then(|value| value.get("workspaces")),
    ]
    .into_iter()
    .flatten()
    .find_map(|tables| {
        let table = match catalog {
            "" | "default" => tables
                .get("catalog")
                .or_else(|| tables.get("catalogs")?.get("default")),
            name => tables.get("catalogs")?.get(name),
        }?;
        table.get("astro")?.as_str().map(str::to_owned)
    })
}

fn read_json(path: &PathBuf) -> Option<Value> {
    serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()
}

fn read_yaml(path: &PathBuf) -> Option<Value> {
    serde_yaml_ng::from_str(&std::fs::read_to_string(path).ok()?).ok()
}

fn default_of_version(requirement: &str) -> AstroCompressHtml {
    match newest_major(requirement) {
        Some(0..=2) => AstroCompressHtml::None,
        Some(3..=6) => AstroCompressHtml::Html,
        _ => AstroCompressHtml::Jsx,
    }
}

fn newest_major(requirement: &str) -> Option<u32> {
    let requirement = requirement
        .strip_prefix("npm:")
        .map_or(requirement, |alias| {
            alias.rsplit_once('@').map_or("", |(_, version)| version)
        });
    let newest = requirement.rsplit("||").next()?.trim();
    let number = |version: &str| {
        version
            .trim_start_matches(['^', '~', '=', 'v', ' '])
            .split(|c: char| !c.is_ascii_digit())
            .next()?
            .parse::<u32>()
            .ok()
    };
    if let Some((_, limit)) = newest.rsplit_once('<') {
        let major = number(limit)?;
        let excludes_major = !limit.starts_with('=')
            && !limit
                .split('.')
                .skip(1)
                .any(|part| part.starts_with(|c: char| matches!(c, '1'..='9')));
        return Some(major.saturating_sub(u32::from(excludes_major)));
    }
    let version = newest.rsplit_once(" - ").map_or(newest, |(_, last)| last);
    number(version)
}
