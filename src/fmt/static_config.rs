use std::collections::HashMap;
use std::path::Path;

use anyhow::{Result, anyhow, bail};
use oxc_allocator::Allocator;
use oxc_ast::ast::{
    ArrayExpressionElement, AssignmentTarget, BindingPattern, Declaration,
    ExportDefaultDeclarationKind, Expression, ObjectPropertyKind, Statement,
};
use oxc_parser::Parser;
use oxc_span::SourceType;
use serde_json::{Map, Number, Value};

pub(super) fn evaluate(path: &Path, text: &str) -> Result<Value> {
    let allocator = Allocator::default();
    let source_type = SourceType::from_path(path).unwrap_or_default();
    let parsed = Parser::new(&allocator, text, source_type).parse();
    if let Some(error) = parsed.diagnostics.first() {
        bail!("{error}");
    }
    let mut bindings = HashMap::new();
    let mut exported = None;
    for statement in &parsed.program.body {
        match statement {
            Statement::VariableDeclaration(declaration) => {
                for declarator in &declaration.declarations {
                    if let (BindingPattern::BindingIdentifier(id), Some(init)) =
                        (&declarator.id, &declarator.init)
                    {
                        _ = bindings.insert(id.name.as_str(), init);
                    }
                }
            }
            Statement::ExportDeclaration(named) => {
                if let Declaration::VariableDeclaration(declaration) = &named.declaration {
                    for declarator in &declaration.declarations {
                        if let (BindingPattern::BindingIdentifier(id), Some(init)) =
                            (&declarator.id, &declarator.init)
                        {
                            _ = bindings.insert(id.name.as_str(), init);
                        }
                    }
                }
            }
            Statement::ExportDefaultDeclaration(default) => {
                if let Some(expression) = default.declaration.as_expression() {
                    exported = Some(expression);
                } else if !matches!(
                    default.declaration,
                    ExportDefaultDeclarationKind::TSInterfaceDeclaration(_)
                ) {
                    bail!("the default export is not an object literal");
                }
            }
            Statement::ExpressionStatement(statement) => {
                if let Expression::AssignmentExpression(assign) = &statement.expression
                    && let AssignmentTarget::StaticMemberExpression(member) = &assign.left
                    && member.property.name == "exports"
                    && matches!(&member.object, Expression::Identifier(id) if id.name == "module")
                {
                    exported = Some(&assign.right);
                }
            }
            _ => {}
        }
    }
    let exported = exported.ok_or_else(|| anyhow!("no default export or module.exports found"))?;
    eval(exported, &bindings, 0)
}

fn eval(
    expression: &Expression<'_>,
    bindings: &HashMap<&str, &Expression<'_>>,
    depth: usize,
) -> Result<Value> {
    if depth > 32 {
        bail!("config is nested too deeply to read statically");
    }
    let next = depth + 1;
    Ok(match expression.get_inner_expression() {
        Expression::ObjectExpression(object) => {
            let mut map = Map::new();
            for property in &object.properties {
                match property {
                    ObjectPropertyKind::ObjectProperty(property) => {
                        let key = property
                            .key
                            .static_name()
                            .and_then(|name| name.as_str().map(str::to_owned))
                            .ok_or_else(|| anyhow!("computed keys cannot be read statically"))?;
                        drop(map.insert(key, eval(&property.value, bindings, next)?));
                    }
                    ObjectPropertyKind::SpreadProperty(spread) => {
                        if let Value::Object(inner) = eval(&spread.argument, bindings, next)? {
                            map.extend(inner);
                        }
                    }
                    ObjectPropertyKind::MethodProperty(_) => {
                        bail!("methods cannot be read statically")
                    }
                }
            }
            Value::Object(map)
        }
        Expression::ArrayExpression(array) => Value::Array(
            array
                .elements
                .iter()
                .map(|element| match element {
                    ArrayExpressionElement::SpreadElement(_)
                    | ArrayExpressionElement::Elision(_) => {
                        Err(anyhow!("array spreads cannot be read statically"))
                    }
                    other => eval(other.to_expression(), bindings, next),
                })
                .collect::<Result<_>>()?,
        ),
        Expression::StringLiteral(literal) => Value::String(text(literal.value)?),
        Expression::BooleanLiteral(literal) => Value::Bool(literal.value),
        Expression::NullLiteral(_) => Value::Null,
        Expression::NumericLiteral(literal) => number(literal.value)?,
        Expression::UnaryExpression(unary) if unary.operator.as_str() == "-" => {
            match eval(&unary.argument, bindings, next)? {
                Value::Number(n) => number(-n.as_f64().unwrap_or_default())?,
                _ => bail!("only numbers can be negated statically"),
            }
        }
        Expression::TemplateLiteral(template) if template.expressions.is_empty() => Value::String(
            template
                .quasis
                .iter()
                .map(|q| q.value.cooked.map_or_else(|| text(q.value.raw), text))
                .collect::<Result<String>>()?,
        ),
        Expression::Identifier(identifier) => {
            let bound = bindings
                .get(identifier.name.as_str())
                .ok_or_else(|| anyhow!("`{}` cannot be resolved statically", identifier.name))?;
            eval(bound, bindings, next)?
        }
        Expression::CallExpression(call) if call.arguments.len() == 1 => {
            let argument = call
                .arguments
                .first()
                .and_then(|argument| argument.as_expression())
                .ok_or_else(|| anyhow!("spread arguments cannot be read statically"))?;
            eval(argument, bindings, next)?
        }
        _ => bail!("the config uses an expression that cannot be read statically"),
    })
}

fn text<'a>(value: impl Into<oxc_str::JSStr<'a>>) -> Result<String> {
    value
        .into()
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| anyhow!("strings with lone surrogates cannot be read statically"))
}

fn number(value: f64) -> Result<Value> {
    if value.fract() == 0.0 && value.abs() < 9.0e15 {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "checked integral and in range"
        )]
        return Ok(Value::Number(Number::from(value as i64)));
    }
    Number::from_f64(value)
        .map(Value::Number)
        .ok_or_else(|| anyhow!("{value} is not a valid number"))
}
