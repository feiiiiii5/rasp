use std::collections::{HashMap, HashSet};

use oxc_allocator::Allocator;
use oxc_ast::ast::{
    Argument, ArrowFunctionExpression, BindingPattern, BlockStatement, CallExpression,
    ChainElement, ComputedMemberExpression, Expression, FormalParameter, Function,
    IdentifierReference, ImportDeclaration, JSXAttributeItem, JSXAttributeName, JSXAttributeValue,
    JSXElementName, JSXOpeningElement, ObjectExpression, ObjectPropertyKind, PropertyKey,
    StaticMemberExpression, StringLiteral, TemplateLiteral, VariableDeclarator,
};
use oxc_ast_visit::{Visit, walk};
use oxc_parser::Parser;
use oxc_semantic::ScopeFlags;
use oxc_span::SourceType;

use super::usage::Usage;
use crate::diagnostic::LineIndex;

const FACTORIES: &[&str] = &[
    "useTranslations",
    "getTranslations",
    "useTranslation",
    "getFixedT",
    "useScopedI18n",
    "getScopedI18n",
    "useI18n",
];

const MESSAGE_CALLS: &[&str] = &[
    "formatMessage",
    "intl.formatMessage",
    "defineMessage",
    "msg",
    "t",
    "i18n._",
];

const KEY_ATTRIBUTES: &[&str] = &["i18nKey", "i18n-key", "keypath", "v-t", "data-i18n"];

const ID_ELEMENTS: &[&str] = &[
    "FormattedMessage",
    "FormattedPlural",
    "Trans",
    "T",
    "Translate",
];

#[derive(Clone)]
enum Binding {
    Translator { namespace: String, dynamic: bool },
    Alias(String),
    Shadow,
}

struct Scanner<'s> {
    rel: &'s str,
    text: &'s str,
    base: usize,
    index: &'s LineIndex,
    separator: &'s str,
    functions: &'s HashSet<String>,
    segments: Option<&'s HashSet<String>>,
    scopes: Vec<HashMap<String, Binding>>,
    namespaces: Vec<String>,
    consumed: HashSet<u32>,
    found: Vec<Usage>,
    unqualified: Vec<usize>,
    in_chain: bool,
    aliased: HashSet<u32>,
}

struct Key {
    value: String,
    dynamic: bool,
    at: u32,
}

fn member_path(expression: &Expression<'_>) -> Option<String> {
    match expression.get_inner_expression() {
        Expression::Identifier(id) => Some(id.name.to_string()),
        Expression::ThisExpression(_) => Some("this".to_owned()),
        Expression::StaticMemberExpression(member) => {
            let object = member_path(&member.object)?;
            Some(format!("{object}.{}", member.property.name))
        }
        Expression::ChainExpression(chain) => match &chain.expression {
            ChainElement::StaticMemberExpression(member) => {
                let object = member_path(&member.object)?;
                Some(format!("{object}.{}", member.property.name))
            }
            _ => None,
        },
        _ => None,
    }
}

fn keys_of(expression: &Expression<'_>, out: &mut Vec<Key>) {
    match expression.get_inner_expression() {
        Expression::StringLiteral(literal) => out.push(Key {
            value: literal.value.as_str().unwrap_or_default().to_owned(),
            dynamic: false,
            at: literal.span.start + 1,
        }),
        Expression::TemplateLiteral(template) => out.push(template_key(template)),
        Expression::ConditionalExpression(conditional) => {
            keys_of(&conditional.consequent, out);
            keys_of(&conditional.alternate, out);
        }
        Expression::LogicalExpression(logical) => {
            keys_of(&logical.left, out);
            keys_of(&logical.right, out);
        }
        other => out.push(Key {
            value: String::new(),
            dynamic: true,
            at: oxc_span::GetSpan::span(other).start,
        }),
    }
}

fn template_key(template: &TemplateLiteral<'_>) -> Key {
    let first = template
        .quasis
        .first()
        .and_then(|q| q.value.cooked)
        .and_then(oxc_str::JSStr::as_str)
        .unwrap_or_default()
        .to_owned();
    Key {
        value: first,
        dynamic: !template.expressions.is_empty(),
        at: template.span.start + 1,
    }
}

fn object_string(object: &ObjectExpression<'_>, name: &str) -> Option<Key> {
    object.properties.iter().find_map(|property| {
        let ObjectPropertyKind::ObjectProperty(property) = property else {
            return None;
        };
        let key = property.key.static_name()?;
        if key.as_str() != Some(name) {
            return None;
        }
        let mut keys = Vec::new();
        keys_of(&property.value, &mut keys);
        keys.into_iter().next()
    })
}

pub(super) fn namespace_of(call: &CallExpression<'_>, factory: &str) -> (String, bool) {
    let argument = if factory == "getFixedT" {
        call.arguments.get(1)
    } else {
        call.arguments.first()
    };
    let Some(expression) = argument.and_then(Argument::as_expression) else {
        return (String::new(), false);
    };
    let key = match expression.get_inner_expression() {
        Expression::ObjectExpression(object) => object_string(object, "namespace"),
        Expression::ArrayExpression(array) => array
            .elements
            .first()
            .and_then(|e| e.as_expression())
            .and_then(|e| {
                let mut keys = Vec::new();
                keys_of(e, &mut keys);
                keys.into_iter().next()
            }),
        other => {
            let mut keys = Vec::new();
            keys_of(other, &mut keys);
            keys.into_iter()
                .next()
                .filter(|k| !k.value.is_empty() || k.dynamic)
        }
    };
    key.map_or((String::new(), false), |k| (k.value, k.dynamic))
}

pub(super) fn factory_call<'b, 'a>(
    expression: &'b Expression<'a>,
) -> Option<(&'b CallExpression<'a>, String)> {
    let mut inner = expression.get_inner_expression();
    if let Expression::AwaitExpression(awaited) = inner {
        inner = awaited.argument.get_inner_expression();
    }
    let Expression::CallExpression(call) = inner else {
        return None;
    };
    let path = member_path(&call.callee)?;
    let name = path.rsplit('.').next().unwrap_or(&path).to_owned();
    FACTORIES.contains(&name.as_str()).then_some((call, name))
}

impl Scanner<'_> {
    fn expand(&self, path: &str) -> String {
        let (head, rest) = path.split_once('.').unwrap_or((path, ""));
        match self.lookup(head) {
            Some(Binding::Alias(target)) if rest.is_empty() => target.clone(),
            Some(Binding::Alias(target)) => format!("{target}.{rest}"),
            _ => path.to_owned(),
        }
    }

    fn chain_of(&self, expression: &Expression<'_>) -> Option<String> {
        match expression.get_inner_expression() {
            Expression::StaticMemberExpression(_) | Expression::ChainExpression(_) => {
                member_path(expression).map(|path| self.expand(&path))
            }
            Expression::Identifier(id) => match self.lookup(&id.name) {
                Some(Binding::Alias(target)) => Some(target.clone()),
                _ => None,
            },
            _ => None,
        }
    }

    fn known(&self, name: &str) -> bool {
        let last = name.rsplit(['.', ':']).next().unwrap_or(name);
        let last = last.rsplit(self.separator).next().unwrap_or(last);
        self.segments.is_none_or(|segments| segments.contains(last))
    }

    fn chain_usage(&mut self, path: &str, whole: bool, at: u32) {
        if !self.known(path) {
            return;
        }
        let separator = self.separator;
        let key = path.replace('.', separator);
        let mut tails: Vec<String> = path
            .match_indices('.')
            .filter_map(|(at, _)| path.get(at + 1..))
            .map(|tail| tail.replace('.', separator))
            .collect();
        let mut usage = Usage {
            soft: true,
            unbound: true,
            ..self.usage(key, at)
        };
        if whole {
            tails.retain(|tail| tail.contains(separator));
            usage.unbound = false;
            usage.dynamic = true;
            usage.key.push_str(separator);
            usage.alternatives = tails
                .into_iter()
                .map(|t| format!("{t}{separator}"))
                .collect();
        } else {
            usage.alternatives = tails;
        }
        self.found.push(usage);
    }

    fn lookup(&self, name: &str) -> Option<&Binding> {
        self.scopes.iter().rev().find_map(|scope| scope.get(name))
    }

    fn declare(&mut self, name: &str, binding: Binding) {
        if let Some(scope) = self.scopes.last_mut() {
            drop(scope.insert(name.to_owned(), binding));
        }
    }

    fn shadow(&mut self, pattern: &BindingPattern<'_>) {
        for id in pattern.get_binding_identifiers() {
            let name = id.name.to_string();
            if self.lookup(&name).is_some() || self.functions.contains(&name) {
                self.declare(&name, Binding::Shadow);
            }
        }
    }

    fn usage(&self, key: String, at: u32) -> Usage {
        let (line, column) = self.index.position(self.text, self.base + at as usize);
        Usage {
            key,
            dynamic: false,
            soft: false,
            unbound: false,
            alternatives: Vec::new(),
            rel: self.rel.to_owned(),
            line,
            column,
        }
    }

    fn push(&mut self, usage: Usage, qualify: bool) {
        if usage.key.is_empty() && !usage.dynamic {
            return;
        }
        if qualify {
            self.unqualified.push(self.found.len());
        }
        self.found.push(usage);
    }

    fn qualify(&self, key: &str) -> Vec<String> {
        if key.contains(':') {
            return Vec::new();
        }
        self.namespaces
            .iter()
            .map(|ns| format!("{ns}{}{key}", self.separator))
            .collect()
    }

    fn emit_key(&mut self, key: Key, scope: Option<(String, bool)>) {
        _ = self.consumed.insert(key.at.saturating_sub(1));
        if let Some((namespace, true)) = &scope {
            let usage = Usage {
                dynamic: true,
                ..self.usage(namespace.clone(), key.at)
            };
            self.push(usage, false);
            return;
        }
        let unbound = scope.is_none() && !key.value.contains(':');
        let namespace = scope.map(|(ns, _)| ns).filter(|ns| !ns.is_empty());
        let qualify = namespace.is_none();
        let value = match namespace {
            Some(ns) if !key.value.contains(':') => {
                if key.value.is_empty() {
                    format!("{ns}{}", self.separator)
                } else {
                    format!("{ns}{}{}", self.separator, key.value)
                }
            }
            _ => key.value,
        };
        let usage = Usage {
            dynamic: key.dynamic,
            unbound,
            ..self.usage(value, key.at)
        };
        self.push(usage, qualify);
    }

    fn message_descriptor(&mut self, object: &ObjectExpression<'_>) {
        if let Some(key) = object_string(object, "id") {
            self.emit_key(key, Some((String::new(), false)));
        }
    }

    fn translation_call(&mut self, call: &CallExpression<'_>) -> bool {
        let Some(path) = member_path(&call.callee) else {
            return false;
        };
        let (head, modifier) = match path.rsplit_once('.') {
            Some((head, "rich" | "markup" | "raw" | "has")) => (head.to_owned(), true),
            _ => (path.clone(), false),
        };
        let first = call.arguments.first().and_then(Argument::as_expression);
        if let Some(Expression::ObjectExpression(object)) =
            first.map(Expression::get_inner_expression)
            && !modifier
            && (MESSAGE_CALLS.contains(&path.as_str())
                || path.ends_with(".formatMessage")
                || self.functions.contains(&path))
        {
            self.message_descriptor(object);
            return true;
        }
        if path == "defineMessages" {
            if let Some(Expression::ObjectExpression(object)) =
                first.map(Expression::get_inner_expression)
            {
                for property in &object.properties {
                    if let ObjectPropertyKind::ObjectProperty(property) = property
                        && let Expression::ObjectExpression(inner) =
                            property.value.get_inner_expression()
                    {
                        self.message_descriptor(inner);
                    }
                }
            }
            return true;
        }
        let binding = if head.contains('.') {
            None
        } else {
            self.lookup(&head).cloned()
        };
        let scope = match binding {
            Some(Binding::Translator { namespace, dynamic }) => Some((namespace, dynamic)),
            Some(Binding::Shadow) | None if self.functions.contains(&head) => None,
            _ => return false,
        };
        let Some(first) = first else {
            return true;
        };
        let explicit = call
            .arguments
            .get(1)
            .and_then(Argument::as_expression)
            .and_then(|e| match e.get_inner_expression() {
                Expression::ObjectExpression(object) => object_string(object, "ns"),
                _ => None,
            })
            .filter(|k| !k.dynamic && !k.value.is_empty());
        let mut keys = Vec::new();
        keys_of(first, &mut keys);
        for mut key in keys {
            if let Some(ns) = &explicit
                && !key.value.contains(':')
            {
                key.value = format!("{}:{}", ns.value, key.value);
            }
            self.emit_key(key, scope.clone());
        }
        true
    }
}

impl<'a> Visit<'a> for Scanner<'_> {
    fn visit_function(&mut self, it: &Function<'a>, flags: ScopeFlags) {
        self.scopes.push(HashMap::new());
        walk::walk_function(self, it, flags);
        drop(self.scopes.pop());
    }

    fn visit_arrow_function_expression(&mut self, it: &ArrowFunctionExpression<'a>) {
        self.scopes.push(HashMap::new());
        walk::walk_arrow_function_expression(self, it);
        drop(self.scopes.pop());
    }

    fn visit_block_statement(&mut self, it: &BlockStatement<'a>) {
        self.scopes.push(HashMap::new());
        walk::walk_block_statement(self, it);
        drop(self.scopes.pop());
    }

    fn visit_formal_parameter(&mut self, it: &FormalParameter<'a>) {
        self.shadow(&it.pattern);
        walk::walk_formal_parameter(self, it);
    }

    fn visit_variable_declarator(&mut self, it: &VariableDeclarator<'a>) {
        if let Some((call, factory)) = it.init.as_ref().and_then(factory_call) {
            let (namespace, dynamic) = namespace_of(call, &factory);
            if !dynamic && !namespace.is_empty() && !self.namespaces.contains(&namespace) {
                self.namespaces.push(namespace.clone());
            }
            let binding = Binding::Translator { namespace, dynamic };
            match &it.id {
                BindingPattern::BindingIdentifier(id) => {
                    self.declare(&id.name, binding);
                }
                BindingPattern::ObjectPattern(object) => {
                    for property in &object.properties {
                        let named_t = matches!(&property.key, PropertyKey::StaticIdentifier(k) if k.name == "t");
                        if named_t && let Some(id) = property.value.get_binding_identifier() {
                            self.declare(&id.name, binding.clone());
                        }
                    }
                }
                _ => self.shadow(&it.id),
            }
        } else if let Some(path) = it.init.as_ref().and_then(|init| self.chain_of(init)) {
            if let Some(init) = &it.init {
                _ = self
                    .aliased
                    .insert(oxc_span::GetSpan::span(init.get_inner_expression()).start);
            }
            match &it.id {
                BindingPattern::BindingIdentifier(id) => {
                    self.declare(&id.name, Binding::Alias(path));
                }
                BindingPattern::ObjectPattern(object) => {
                    for property in &object.properties {
                        let key = property.key.static_name();
                        let name = key.as_ref().and_then(|k| k.as_str());
                        if let (Some(name), Some(id)) =
                            (name, property.value.get_binding_identifier())
                        {
                            self.declare(&id.name, Binding::Alias(format!("{path}.{name}")));
                        }
                    }
                }
                _ => self.shadow(&it.id),
            }
        } else {
            self.shadow(&it.id);
        }
        walk::walk_variable_declarator(self, it);
    }

    fn visit_call_expression(&mut self, it: &CallExpression<'a>) {
        _ = self.translation_call(it);
        walk::walk_call_expression(self, it);
    }

    fn visit_jsx_opening_element(&mut self, it: &JSXOpeningElement<'a>) {
        let element = match &it.name {
            JSXElementName::Identifier(id) => id.name.to_string(),
            JSXElementName::IdentifierReference(id) => id.name.to_string(),
            _ => String::new(),
        };
        let mut namespace = None;
        for item in &it.attributes {
            if let JSXAttributeItem::Attribute(attribute) = item
                && let JSXAttributeName::Identifier(name) = &attribute.name
                && name.name == "ns"
                && let Some(JSXAttributeValue::StringLiteral(literal)) = &attribute.value
            {
                namespace = literal.value.as_str().map(str::to_owned);
            }
        }
        for item in &it.attributes {
            let JSXAttributeItem::Attribute(attribute) = item else {
                continue;
            };
            let name = match &attribute.name {
                JSXAttributeName::Identifier(id) => id.name.to_string(),
                JSXAttributeName::NamespacedName(n) => {
                    format!("{}:{}", n.namespace.name, n.name.name)
                }
            };
            let is_key = KEY_ATTRIBUTES.contains(&name.as_str())
                || (name == "id" && ID_ELEMENTS.contains(&element.as_str()));
            if !is_key {
                continue;
            }
            let mut keys = Vec::new();
            match &attribute.value {
                Some(JSXAttributeValue::StringLiteral(literal)) => keys.push(Key {
                    value: literal.value.as_str().unwrap_or_default().to_owned(),
                    dynamic: false,
                    at: literal.span.start + 1,
                }),
                Some(JSXAttributeValue::ExpressionContainer(container)) => {
                    if let Some(expression) = container.expression.as_expression() {
                        keys_of(expression, &mut keys);
                    }
                }
                _ => {}
            }
            for key in keys {
                let scope = namespace
                    .clone()
                    .map_or((String::new(), false), |ns| (ns, false));
                self.emit_key(key, Some(scope));
            }
        }
        walk::walk_jsx_opening_element(self, it);
    }

    fn visit_import_declaration(&mut self, _: &ImportDeclaration<'a>) {}

    fn visit_static_member_expression(&mut self, it: &StaticMemberExpression<'a>) {
        if self.in_chain {
            walk::walk_static_member_expression(self, it);
            return;
        }
        let path = member_path(&it.object)
            .map(|object| self.expand(&format!("{object}.{}", it.property.name)));
        let Some(path) = path else {
            walk::walk_static_member_expression(self, it);
            return;
        };
        if !self.aliased.contains(&it.span.start) {
            self.chain_usage(&path, false, it.span.start);
        }
        self.in_chain = true;
        walk::walk_static_member_expression(self, it);
        self.in_chain = false;
    }

    fn visit_computed_member_expression(&mut self, it: &ComputedMemberExpression<'a>) {
        let path = member_path(&it.object).map(|object| self.expand(&object));
        match path {
            Some(path) if !self.in_chain && path.contains('.') => {
                match it.expression.get_inner_expression() {
                    Expression::StringLiteral(literal) => {
                        let name = literal.value.as_str().unwrap_or_default();
                        self.chain_usage(&format!("{path}.{name}"), false, it.span.start);
                    }
                    _ => self.chain_usage(&path, true, it.span.start),
                }
                let outer = self.in_chain;
                self.in_chain = true;
                self.visit_expression(&it.object);
                self.in_chain = outer;
                self.visit_expression(&it.expression);
            }
            _ => walk::walk_computed_member_expression(self, it),
        }
    }

    fn visit_identifier_reference(&mut self, it: &IdentifierReference<'a>) {
        if self.in_chain {
            return;
        }
        if let Some(Binding::Alias(path)) = self.lookup(&it.name).cloned() {
            self.chain_usage(&path, true, it.span.start);
        }
    }

    fn visit_string_literal(&mut self, it: &StringLiteral<'a>) {
        if self.consumed.contains(&it.span.start) {
            return;
        }
        let Some(value) = it.value.as_str() else {
            return;
        };
        if value.is_empty() || value.len() > 200 || !keyish(value) || !self.known(value) {
            return;
        }
        let usage = Usage {
            soft: true,
            unbound: true,
            ..self.usage(value.to_owned(), it.span.start + 1)
        };
        self.push(usage, true);
    }
}

fn keyish(value: &str) -> bool {
    let mut chars = value.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_' || c == '$')
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '$' | '.' | ':' | '-'))
}

pub(crate) struct Block<'t> {
    pub(crate) offset: usize,
    pub(crate) source: &'t str,
    pub(crate) source_type: SourceType,
}

pub(crate) fn source_type(ext: &str) -> Option<SourceType> {
    SourceType::from_extension(ext).ok()
}

pub(crate) fn scan_blocks(
    rel: &str,
    text: &str,
    blocks: &[Block<'_>],
    separator: &str,
    functions: &HashSet<String>,
    segments: Option<&HashSet<String>>,
) -> Option<Vec<Usage>> {
    let index = LineIndex::new(text);
    let mut found = Vec::new();
    for block in blocks {
        let allocator = Allocator::default();
        let parsed = Parser::new(&allocator, block.source, block.source_type).parse();
        if !parsed.diagnostics.is_empty() && parsed.program.body.is_empty() {
            return None;
        }
        let mut scanner = Scanner {
            rel,
            text,
            base: block.offset,
            index: &index,
            separator,
            functions,
            segments,
            scopes: vec![HashMap::new()],
            namespaces: Vec::new(),
            consumed: HashSet::new(),
            found: Vec::new(),
            unqualified: Vec::new(),
            in_chain: false,
            aliased: HashSet::new(),
        };
        scanner.visit_program(&parsed.program);
        for at in std::mem::take(&mut scanner.unqualified) {
            let alternatives = scanner
                .found
                .get(at)
                .map_or_else(Vec::new, |u| scanner.qualify(&u.key));
            if let Some(usage) = scanner.found.get_mut(at) {
                usage.alternatives = alternatives;
            }
        }
        found.append(&mut scanner.found);
    }
    Some(found)
}
