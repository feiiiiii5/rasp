use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use anyhow::{Context, Result, anyhow, bail};
use oxc_allocator::Allocator;
use oxc_ast::ast::{
    Argument, ArrayExpression, ArrayExpressionElement, AssignmentTarget, BindingPattern,
    CallExpression, Declaration, ExportDefaultDeclarationKind, Expression, ImportDeclaration,
    ImportDeclarationSpecifier, LogicalOperator, MemberExpression, ObjectExpression,
    ObjectPropertyKind, PropertyKey, Statement, TaggedTemplateExpression, TemplateLiteral,
    UnaryExpression, VariableDeclaration,
};
use oxc_parser::Parser;
use oxc_resolver::{ResolveOptions, Resolver};
use oxc_span::SourceType;
use serde_json::{Map, Number, Value};

const MAX_MODULES: usize = 16;
const MAX_DEPTH: usize = 64;

static REQUIRE: LazyLock<Resolver> = LazyLock::new(|| resolver(&["node", "require"]));
static IMPORT: LazyLock<Resolver> = LazyLock::new(|| resolver(&["node", "import"]));

fn resolver(conditions: &[&str]) -> Resolver {
    Resolver::new(ResolveOptions {
        condition_names: conditions.iter().map(|c| (*c).to_owned()).collect(),
        builtin_modules: true,
        ..ResolveOptions::default()
    })
}

pub(super) fn evaluate(path: &Path) -> Result<Value> {
    Modules::default()
        .load(path, &Want::Default)
        .map(|value| value.unwrap_or(Value::Null))
}

pub(super) fn evaluate_external(config: &Path, spec: &str) -> Result<Value> {
    let target = resolve(config, spec, &REQUIRE).or_else(|_| resolve(config, spec, &IMPORT))?;
    Modules::default()
        .load(&target, &Want::Default)
        .map(|value| value.unwrap_or(Value::Null))
}

fn resolve(from: &Path, spec: &str, resolver: &Resolver) -> Result<PathBuf> {
    let dir = dunce::simplified(from.parent().unwrap_or(from));
    let found = resolver
        .resolve(dir, spec)
        .map_err(|error| anyhow!("`{spec}` cannot be resolved: {error}"))?;
    Ok(found.full_path())
}

#[derive(Clone)]
enum Want {
    Default,
    Exports,
    Named(String),
}

impl Want {
    fn import(name: &str) -> Self {
        if name == "default" {
            Self::Default
        } else {
            Self::Named(name.to_owned())
        }
    }
}

enum Binding<'s, 'a> {
    Value(&'s Expression<'a>),
    Pick(&'s Expression<'a>, String),
    Rest(&'s Expression<'a>, Vec<String>),
    Import(String, Want),
}

enum Exported<'s, 'a> {
    Value(&'s Expression<'a>),
    Local(&'a str),
    From(String, Want),
}

struct Module<'s, 'a> {
    scope: Scope<'s, 'a>,
    commonjs: Option<&'s Expression<'a>>,
    default: Option<Exported<'s, 'a>>,
    named: HashMap<&'a str, Exported<'s, 'a>>,
}

const NOT_DECLARATIONS: &str =
    "top-level statements that are not declarations cannot be read statically";

impl<'s, 'a> Module<'s, 'a> {
    fn statement(&mut self, statement: &'s Statement<'a>) -> Result<()> {
        match statement {
            Statement::VariableDeclaration(declaration) => self.declare(declaration, false)?,
            Statement::ImportDeclaration(import) => self.import(import)?,
            Statement::ExportDeclaration(export) => {
                if let Declaration::VariableDeclaration(declaration) = &export.declaration {
                    self.declare(declaration, true)?;
                }
            }
            Statement::ExportNamedDeclaration(export) => {
                for specifier in export
                    .specifiers
                    .iter()
                    .filter(|s| !s.export_kind.is_type())
                {
                    let local = specifier.local.name().as_str();
                    self.export(specifier.exported.name().as_str(), Exported::Local(local));
                }
            }
            Statement::ExportFromDeclaration(export) => {
                let spec = text_of(export.source.value)?;
                for specifier in export
                    .specifiers
                    .iter()
                    .filter(|s| !s.export_kind.is_type())
                {
                    let want = Want::import(specifier.local.name().as_str());
                    self.export(
                        specifier.exported.name().as_str(),
                        Exported::From(spec.clone(), want),
                    );
                }
            }
            Statement::ExportDefaultDeclaration(export) => {
                if let Some(expression) = export.declaration.as_expression() {
                    self.default = Some(Exported::Value(expression));
                } else if !matches!(
                    export.declaration,
                    ExportDefaultDeclarationKind::TSInterfaceDeclaration(_)
                ) {
                    bail!("the default export is not an object literal");
                }
            }
            Statement::ExpressionStatement(statement) => match &statement.expression {
                Expression::AssignmentExpression(assign) if is_commonjs(&assign.left) => {
                    self.commonjs = Some(&assign.right);
                }
                _ => bail!(NOT_DECLARATIONS),
            },
            Statement::FunctionDeclaration(_)
            | Statement::EmptyStatement(_)
            | Statement::TSTypeAliasDeclaration(_)
            | Statement::TSInterfaceDeclaration(_) => {}
            _ => bail!(NOT_DECLARATIONS),
        }
        Ok(())
    }

    fn declare(&mut self, declaration: &'s VariableDeclaration<'a>, export: bool) -> Result<()> {
        for declarator in &declaration.declarations {
            let Some(init) = &declarator.init else {
                continue;
            };
            if has_effects(init) {
                bail!("a top-level call other than require() cannot be read statically");
            }
            if export && let BindingPattern::BindingIdentifier(id) = &declarator.id {
                drop(self.named.insert(id.name.as_str(), Exported::Value(init)));
            }
            bind(&mut self.scope.bindings, &declarator.id, init);
        }
        Ok(())
    }

    fn import(&mut self, import: &'s ImportDeclaration<'a>) -> Result<()> {
        if import.import_kind.is_type() {
            return Ok(());
        }
        let spec = text_of(import.source.value)?;
        for specifier in import.specifiers.iter().flatten() {
            let (local, want) = match specifier {
                ImportDeclarationSpecifier::ImportDefaultSpecifier(s) => {
                    (s.local.name.as_str(), Want::Default)
                }
                ImportDeclarationSpecifier::ImportSpecifier(s) if !s.import_kind.is_type() => (
                    s.local.name.as_str(),
                    Want::import(s.imported.name().as_str()),
                ),
                _ => continue,
            };
            drop(
                self.scope
                    .bindings
                    .insert(local, Binding::Import(spec.clone(), want)),
            );
        }
        Ok(())
    }

    fn export(&mut self, name: &'a str, export: Exported<'s, 'a>) {
        if name == "default" {
            self.default = Some(export);
        } else {
            drop(self.named.insert(name, export));
        }
    }
}

struct Scope<'s, 'a> {
    path: &'s Path,
    bindings: HashMap<&'a str, Binding<'s, 'a>>,
}

#[derive(Default)]
struct Modules {
    stack: Vec<PathBuf>,
}

impl Modules {
    fn load(&mut self, path: &Path, want: &Want) -> Result<Option<Value>> {
        if self.stack.iter().any(|seen| seen == path) {
            bail!("{} imports itself", path.display());
        }
        if self.stack.len() >= MAX_MODULES {
            bail!("config imports are nested too deeply to read statically");
        }
        let text = crate::engine::read_text(path)
            .with_context(|| format!("cannot read {}", path.display()))?;
        let ext = path
            .extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        if ext == "json" {
            let value: Value = serde_json::from_str(&text)
                .with_context(|| format!("invalid JSON in {}", path.display()))?;
            return Ok(match want {
                Want::Named(key) => value.get(key).cloned(),
                Want::Default | Want::Exports => Some(value),
            });
        }
        if !matches!(ext.as_str(), "js" | "cjs" | "mjs" | "ts" | "cts" | "mts") {
            bail!("{} is not a JavaScript or JSON module", path.display());
        }
        self.stack.push(path.to_path_buf());
        let result = self.module(path, &text, want);
        drop(self.stack.pop());
        result
    }

    fn module(&mut self, path: &Path, text: &str, want: &Want) -> Result<Option<Value>> {
        let allocator = Allocator::default();
        let source_type = SourceType::from_path(path).unwrap_or_default();
        let parsed = Parser::new(&allocator, text, source_type).parse();
        if let Some(error) = parsed.diagnostics.first() {
            bail!("{error}");
        }
        let mut module = Module {
            scope: Scope {
                path,
                bindings: HashMap::new(),
            },
            commonjs: None,
            default: None,
            named: HashMap::new(),
        };
        for statement in &parsed.program.body {
            module.statement(statement)?;
        }
        let Module {
            scope,
            commonjs,
            default,
            mut named,
        } = module;
        if let Some(value) = commonjs {
            let value = self.eval(value, &scope, 0)?;
            return Ok(match want {
                Want::Named(key) => value.and_then(|v| v.get(key).cloned()),
                Want::Default | Want::Exports => value,
            });
        }
        let export = match want {
            Want::Exports => bail!(
                "{} is an ES module, so require() of it cannot be read statically",
                path.display()
            ),
            Want::Default => {
                default.ok_or_else(|| anyhow!("no default export or module.exports found"))?
            }
            Want::Named(key) => named
                .remove(key.as_str())
                .ok_or_else(|| anyhow!("`{key}` is not exported by {}", path.display()))?,
        };
        match export {
            Exported::Value(expression) => self.eval(expression, &scope, 0),
            Exported::Local(local) => self.identifier(local, &scope, 0),
            Exported::From(spec, want) => self.import(&scope, &spec, &want),
        }
    }

    fn import(&mut self, scope: &Scope<'_, '_>, spec: &str, want: &Want) -> Result<Option<Value>> {
        let target = resolve(scope.path, spec, &IMPORT)?;
        self.load(&target, want)
    }

    fn require(&mut self, scope: &Scope<'_, '_>, spec: &str) -> Result<Option<Value>> {
        let target = resolve(scope.path, spec, &REQUIRE)?;
        self.load(&target, &Want::Exports)
    }

    fn identifier(
        &mut self,
        name: &str,
        scope: &Scope<'_, '_>,
        depth: usize,
    ) -> Result<Option<Value>> {
        let Some(binding) = scope.bindings.get(name) else {
            if name == "undefined" {
                return Ok(None);
            }
            bail!("`{name}` cannot be resolved statically");
        };
        match binding {
            Binding::Value(expression) => self.eval(expression, scope, depth + 1),
            Binding::Pick(init, key) => Ok(object(self.eval(init, scope, depth + 1)?)?.remove(key)),
            Binding::Rest(init, excluded) => {
                let mut map = object(self.eval(init, scope, depth + 1)?)?;
                map.retain(|key, _| !excluded.contains(key));
                Ok(Some(Value::Object(map)))
            }
            Binding::Import(spec, want) => self.import(scope, spec, want),
        }
    }

    fn eval(
        &mut self,
        expression: &Expression<'_>,
        scope: &Scope<'_, '_>,
        depth: usize,
    ) -> Result<Option<Value>> {
        if depth > MAX_DEPTH {
            bail!("config is nested too deeply to read statically");
        }
        let next = depth + 1;
        let expression = expression.get_inner_expression();
        Ok(Some(match expression {
            Expression::ObjectExpression(object) => self.object(object, scope, next)?,
            Expression::ArrayExpression(array) => self.array(array, scope, next)?,
            Expression::StringLiteral(literal) => Value::String(text_of(literal.value)?),
            Expression::BooleanLiteral(literal) => Value::Bool(literal.value),
            Expression::NullLiteral(_) => Value::Null,
            Expression::NumericLiteral(literal) => number(literal.value)?,
            Expression::UnaryExpression(unary) => return self.unary(unary, scope, next),
            Expression::TemplateLiteral(template) => {
                Value::String(self.template(template, scope, next)?)
            }
            Expression::TaggedTemplateExpression(tagged) => raw_string(tagged, scope)?,
            Expression::Identifier(identifier) => {
                return self.identifier(identifier.name.as_str(), scope, next);
            }
            Expression::StaticMemberExpression(_) | Expression::ComputedMemberExpression(_) => {
                return self.member(expression, scope, next);
            }
            Expression::ChainExpression(chain) => {
                return match chain.expression.as_member_expression() {
                    Some(member) => self.member_parts(member, scope, next),
                    None => bail!("optional calls cannot be read statically"),
                };
            }
            Expression::LogicalExpression(logical) => {
                let left = self.eval(&logical.left, scope, next)?;
                let take_left = match logical.operator {
                    LogicalOperator::Coalesce => !matches!(left, None | Some(Value::Null)),
                    LogicalOperator::Or => truthy(left.as_ref()),
                    LogicalOperator::And => !truthy(left.as_ref()),
                };
                return if take_left {
                    Ok(left)
                } else {
                    self.eval(&logical.right, scope, next)
                };
            }
            Expression::ConditionalExpression(conditional) => {
                let test = self.eval(&conditional.test, scope, next)?;
                let branch = if truthy(test.as_ref()) {
                    &conditional.consequent
                } else {
                    &conditional.alternate
                };
                return self.eval(branch, scope, next);
            }
            Expression::CallExpression(call) if defines_config(call, scope) => {
                let config = call.arguments.first().and_then(Argument::as_expression);
                return config.map_or(Ok(None), |config| self.eval(config, scope, next));
            }
            Expression::CallExpression(call) => {
                return self.require(scope, &required(call, scope)?);
            }
            _ => bail!("the config uses an expression that cannot be read statically"),
        }))
    }

    fn object(
        &mut self,
        object: &ObjectExpression<'_>,
        scope: &Scope<'_, '_>,
        depth: usize,
    ) -> Result<Value> {
        let mut map = Map::new();
        for property in &object.properties {
            match property {
                ObjectPropertyKind::ObjectProperty(property) => {
                    let key = self.key(&property.key, scope, depth)?;
                    let value = match property.value.get_inner_expression() {
                        Expression::ArrayExpression(plugins)
                            if key == "plugins"
                                && plugins.elements.iter().all(|e| e.as_expression().is_some()) =>
                        {
                            Some(self.plugins(plugins, scope, depth))
                        }
                        other => self.eval(other, scope, depth)?,
                    };
                    match value {
                        Some(value) => drop(map.insert(key, value)),
                        None => drop(map.shift_remove(&key)),
                    }
                }
                ObjectPropertyKind::SpreadProperty(spread) => {
                    match self.eval(&spread.argument, scope, depth)? {
                        Some(Value::Object(inner)) => map.extend(inner),
                        None | Some(Value::Null | Value::Bool(_) | Value::Number(_)) => {}
                        Some(_) => bail!("only objects can be spread statically"),
                    }
                }
                ObjectPropertyKind::MethodProperty(_) => {
                    bail!("methods cannot be read statically")
                }
            }
        }
        Ok(Value::Object(map))
    }

    fn array(
        &mut self,
        array: &ArrayExpression<'_>,
        scope: &Scope<'_, '_>,
        depth: usize,
    ) -> Result<Value> {
        let mut items = Vec::new();
        for element in &array.elements {
            match element {
                ArrayExpressionElement::SpreadElement(spread) => {
                    match self.eval(&spread.argument, scope, depth)? {
                        Some(Value::Array(inner)) => items.extend(inner),
                        _ => bail!("only arrays can be spread into an array statically"),
                    }
                }
                ArrayExpressionElement::Elision(_) => {
                    bail!("array holes cannot be read statically")
                }
                other => items.push(
                    self.eval(other.to_expression(), scope, depth)?
                        .unwrap_or(Value::Null),
                ),
            }
        }
        Ok(Value::Array(items))
    }

    fn unary(
        &mut self,
        unary: &UnaryExpression<'_>,
        scope: &Scope<'_, '_>,
        depth: usize,
    ) -> Result<Option<Value>> {
        let value = self.eval(&unary.argument, scope, depth)?;
        Ok(Some(match (unary.operator.as_str(), value) {
            ("-", Some(Value::Number(n))) => number(-n.as_f64().unwrap_or_default())?,
            ("+", Some(Value::Number(n))) => Value::Number(n),
            ("!", value) => Value::Bool(!truthy(value.as_ref())),
            ("void", _) => return Ok(None),
            _ => bail!(
                "the `{}` operator cannot be read statically",
                unary.operator.as_str()
            ),
        }))
    }

    fn member(
        &mut self,
        expression: &Expression<'_>,
        scope: &Scope<'_, '_>,
        depth: usize,
    ) -> Result<Option<Value>> {
        match expression.as_member_expression() {
            Some(member) => self.member_parts(member, scope, depth),
            None => bail!("the config uses an expression that cannot be read statically"),
        }
    }

    fn member_parts(
        &mut self,
        member: &MemberExpression<'_>,
        scope: &Scope<'_, '_>,
        depth: usize,
    ) -> Result<Option<Value>> {
        let object = member.object();
        let optional = member.optional() || short_circuits(object);
        let base = self.eval(object, scope, depth + 1)?;
        let key = match member {
            MemberExpression::StaticMemberExpression(member) => {
                member.property.name.as_str().to_owned()
            }
            MemberExpression::ComputedMemberExpression(member) => {
                match self.eval(&member.expression, scope, depth + 1)? {
                    Some(Value::String(key)) => key,
                    Some(Value::Number(n)) => n.to_string(),
                    _ => bail!("computed member keys must be strings or numbers"),
                }
            }
            MemberExpression::PrivateFieldExpression(_) => {
                bail!("private fields cannot be read statically")
            }
        };
        member_of(base, &key, optional)
    }

    fn plugins(
        &mut self,
        plugins: &ArrayExpression<'_>,
        scope: &Scope<'_, '_>,
        depth: usize,
    ) -> Value {
        Value::Array(
            plugins
                .elements
                .iter()
                .filter_map(ArrayExpressionElement::as_expression)
                .map(|expression| match self.eval(expression, scope, depth) {
                    Ok(Some(Value::String(name))) => Value::String(name),
                    _ => Value::String("[plugin object]".to_owned()),
                })
                .collect(),
        )
    }

    fn key(
        &mut self,
        key: &PropertyKey<'_>,
        scope: &Scope<'_, '_>,
        depth: usize,
    ) -> Result<String> {
        if let Some(name) = key.static_name() {
            return name
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| anyhow!("keys with lone surrogates cannot be read statically"));
        }
        match key.as_expression().map(|e| self.eval(e, scope, depth)) {
            Some(Ok(Some(Value::String(key)))) => Ok(key),
            Some(Err(error)) => Err(error),
            _ => bail!("computed keys cannot be read statically"),
        }
    }

    fn template(
        &mut self,
        template: &TemplateLiteral<'_>,
        scope: &Scope<'_, '_>,
        depth: usize,
    ) -> Result<String> {
        let mut out = String::new();
        for (index, quasi) in template.quasis.iter().enumerate() {
            let cooked = quasi
                .value
                .cooked
                .ok_or_else(|| anyhow!("invalid escape in a template literal"))?;
            out.push_str(&text_of(cooked)?);
            if let Some(expression) = template.expressions.get(index) {
                match self.eval(expression, scope, depth)? {
                    Some(Value::String(s)) => out.push_str(&s),
                    Some(Value::Bool(b)) => out.push_str(if b { "true" } else { "false" }),
                    Some(Value::Number(n)) if n.is_i64() => out.push_str(&n.to_string()),
                    _ => bail!("template values other than strings cannot be read statically"),
                }
            }
        }
        Ok(out)
    }
}

fn raw_string(tagged: &TaggedTemplateExpression<'_>, scope: &Scope<'_, '_>) -> Result<Value> {
    let raw = matches!(&tagged.tag, Expression::StaticMemberExpression(member)
        if member.property.name == "raw"
            && matches!(&member.object, Expression::Identifier(id)
                if id.name == "String" && !scope.bindings.contains_key("String")));
    if !raw || !tagged.quasi.expressions.is_empty() {
        bail!("tagged templates other than String.raw cannot be read statically");
    }
    Ok(Value::String(
        tagged
            .quasi
            .quasis
            .iter()
            .map(|q| q.value.raw.as_str())
            .collect(),
    ))
}

fn required(call: &CallExpression<'_>, scope: &Scope<'_, '_>) -> Result<String> {
    match (&call.callee, call.arguments.as_slice()) {
        (Expression::Identifier(id), [Argument::StringLiteral(spec)])
            if id.name == "require" && !scope.bindings.contains_key("require") =>
        {
            text_of(spec.value)
        }
        _ => bail!("function calls other than require() cannot be read statically"),
    }
}

fn bind<'s, 'a>(
    bindings: &mut HashMap<&'a str, Binding<'s, 'a>>,
    pattern: &'s BindingPattern<'a>,
    init: &'s Expression<'a>,
) {
    match pattern {
        BindingPattern::BindingIdentifier(id) => {
            drop(bindings.insert(id.name.as_str(), Binding::Value(init)));
        }
        BindingPattern::ObjectPattern(object) => {
            let mut taken = Vec::new();
            for property in &object.properties {
                let Some(key) = property
                    .key
                    .static_name()
                    .and_then(|n| n.as_str().map(str::to_owned))
                else {
                    continue;
                };
                taken.push(key.clone());
                if let BindingPattern::BindingIdentifier(id) = &property.value {
                    drop(bindings.insert(id.name.as_str(), Binding::Pick(init, key)));
                }
            }
            if let Some(rest) = &object.rest
                && let BindingPattern::BindingIdentifier(id) = &rest.argument
            {
                drop(bindings.insert(id.name.as_str(), Binding::Rest(init, taken)));
            }
        }
        _ => {}
    }
}

fn has_effects(init: &Expression<'_>) -> bool {
    match init.get_inner_expression() {
        Expression::CallExpression(call) => {
            !matches!(&call.callee, Expression::Identifier(id) if id.name == "require")
        }
        Expression::NewExpression(_)
        | Expression::AssignmentExpression(_)
        | Expression::UpdateExpression(_)
        | Expression::AwaitExpression(_)
        | Expression::SequenceExpression(_) => true,
        _ => false,
    }
}

fn defines_config(call: &CallExpression<'_>, scope: &Scope<'_, '_>) -> bool {
    let Expression::Identifier(callee) = &call.callee else {
        return false;
    };
    matches!(
        scope.bindings.get(callee.name.as_str()),
        Some(Binding::Import(spec, Want::Named(name))) if spec == "oxfmt" && name == "defineConfig"
    )
}

fn is_commonjs(target: &AssignmentTarget<'_>) -> bool {
    matches!(target, AssignmentTarget::StaticMemberExpression(member)
        if member.property.name == "exports"
            && matches!(&member.object, Expression::Identifier(id) if id.name == "module"))
}

fn short_circuits(expression: &Expression<'_>) -> bool {
    expression
        .get_inner_expression()
        .as_member_expression()
        .is_some_and(|member| member.optional() || short_circuits(member.object()))
}

fn object(value: Option<Value>) -> Result<Map<String, Value>> {
    match value {
        Some(Value::Object(map)) => Ok(map),
        None | Some(Value::Null) => bail!("cannot read properties of undefined"),
        Some(_) => bail!("only objects can be destructured statically"),
    }
}

fn member_of(base: Option<Value>, key: &str, optional: bool) -> Result<Option<Value>> {
    Ok(match base {
        Some(Value::Object(mut map)) => map.remove(key),
        Some(Value::Array(items)) => match key {
            "length" => Some(Value::from(items.len())),
            _ => key
                .parse::<usize>()
                .ok()
                .and_then(|i| items.into_iter().nth(i)),
        },
        Some(Value::Bool(_) | Value::Number(_)) => None,
        None | Some(Value::Null) if optional => None,
        None | Some(Value::Null) => bail!("cannot read `{key}` of undefined"),
        Some(Value::String(_)) => bail!("string properties cannot be read statically"),
    })
}

fn truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|n| n != 0.0 && !n.is_nan()),
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Array(_) | Value::Object(_)) => true,
    }
}

fn text_of<'a>(value: impl Into<oxc_str::JSStr<'a>>) -> Result<String> {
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
