use crate::pattern::is_name;
use crate::scan::{Word, scan};
use crate::tree::{
    Attribute, AttributeKind, Await, Chunk, Each, Element, ElementType, If, Kind, Node, Part, Root,
    TagComment, TagName, This, VOID_ELEMENTS, Value,
};

#[derive(Debug)]
pub(crate) struct ParseError {
    pub(crate) message: String,
    pub(crate) at: usize,
}

type Parsed<T> = Result<T, ParseError>;

struct Open<'a> {
    start: usize,
    fragment: Vec<Node<'a>>,
    kind: OpenKind<'a>,
}

enum OpenKind<'a> {
    Root,
    Element(Element<'a>),
    If {
        branches: Vec<(&'a str, Vec<Node<'a>>)>,
        test: &'a str,
        in_else: bool,
    },
    Each {
        each: Each<'a>,
        in_fallback: bool,
    },
    Await {
        block: Await<'a>,
        branch: Branch,
    },
    Key(&'a str),
    Snippet(&'a str),
}

#[derive(Clone, Copy)]
enum Branch {
    Pending,
    Then,
    Catch,
}

pub(crate) struct Parser<'a> {
    text: &'a str,
    at: usize,
    stack: Vec<Open<'a>>,
    root: Root<'a>,
}

fn is_js_space(c: char) -> bool {
    c.is_whitespace() || c == '\u{feff}'
}

const MAX_NESTING: usize = 1000;

fn after_word<'a>(code: &'a str, word: &str) -> Option<&'a str> {
    code.strip_prefix(word)
        .filter(|rest| !rest.starts_with(is_name))
}

fn trim(text: &str) -> &str {
    text.trim_matches(is_js_space)
}

fn implied_end(current: &str, next: &str) -> bool {
    let closers: &[&str] = match current {
        "li" => &["li"],
        "dt" | "dd" => &["dt", "dd"],
        "p" => &[
            "address",
            "article",
            "aside",
            "blockquote",
            "div",
            "dl",
            "fieldset",
            "footer",
            "form",
            "h1",
            "h2",
            "h3",
            "h4",
            "h5",
            "h6",
            "header",
            "hgroup",
            "hr",
            "main",
            "menu",
            "nav",
            "ol",
            "p",
            "pre",
            "section",
            "table",
            "ul",
        ],
        "rt" | "rp" => &["rt", "rp"],
        "optgroup" => &["optgroup"],
        "option" => &["option", "optgroup"],
        "thead" | "tbody" => &["tbody", "tfoot"],
        "tfoot" => &["tbody"],
        "tr" => &["tr", "tbody"],
        "td" | "th" => &["td", "th", "tr"],
        _ => return false,
    };
    closers.contains(&next)
}

fn is_component(name: &str) -> bool {
    name.starts_with(char::is_uppercase) || name.contains('.')
}

fn element_type(name: &str, in_head: bool) -> Option<ElementType> {
    Some(match name {
        "svelte:component" => ElementType::SvelteComponent,
        "svelte:element" => ElementType::SvelteElement,
        "svelte:window" => ElementType::SvelteWindow,
        "svelte:boundary" => ElementType::SvelteBoundary,
        "svelte:options" => ElementType::Options,
        "svelte:head" | "svelte:body" | "svelte:document" | "svelte:self" | "svelte:fragment"
        | "slot" => ElementType::Other,
        "title" if in_head => ElementType::Title,
        _ if name.starts_with("svelte:") => return None,
        _ if is_component(name) => ElementType::Component,
        _ => ElementType::Regular,
    })
}

pub(crate) fn parse(text: &str) -> Parsed<Root<'_>> {
    let mut parser = Parser {
        text,
        at: 0,
        stack: vec![Open {
            start: 0,
            fragment: Vec::new(),
            kind: OpenKind::Root,
        }],
        root: Root::default(),
    };
    parser.run()?;
    Ok(parser.root)
}

impl<'a> Parser<'a> {
    fn rest(&self) -> &'a str {
        self.text.get(self.at..).unwrap_or_default()
    }

    fn slice(&self, start: usize, end: usize) -> &'a str {
        self.text.get(start..end).unwrap_or_default()
    }

    fn error<T>(&self, at: usize, message: impl Into<String>) -> Parsed<T> {
        Err(ParseError {
            message: message.into(),
            at: at.min(self.text.len()),
        })
    }

    fn eat(&mut self, expected: &str) -> bool {
        let found = self.rest().starts_with(expected);
        if found {
            self.at += expected.len();
        }
        found
    }

    fn expect(&mut self, expected: &str) -> Parsed<()> {
        if self.eat(expected) {
            Ok(())
        } else {
            self.error(self.at, format!("expected `{expected}`"))
        }
    }

    fn skip_space(&mut self) {
        self.at += self.rest().len() - self.rest().trim_start_matches(is_js_space).len();
    }

    fn run(&mut self) -> Parsed<()> {
        while !self.rest().is_empty() {
            if self.rest().starts_with('<') {
                self.element()?;
            } else if self.rest().starts_with('{') {
                self.tag()?;
            } else {
                let start = self.at;
                self.at += self.rest().find(['<', '{']).unwrap_or(self.rest().len());
                self.append(start, Kind::Text(self.slice(start, self.at)));
            }
        }
        match self.stack.pop() {
            Some(Open {
                fragment,
                kind: OpenKind::Root,
                ..
            }) => {
                self.root.children = fragment;
                Ok(())
            }
            Some(open) => {
                let what = match &open.kind {
                    OpenKind::Element(element) => format!("`<{}>` is not closed", element.name),
                    _ => "this block is not closed".to_owned(),
                };
                self.error(open.start, what)
            }
            None => Ok(()),
        }
    }

    fn append(&mut self, start: usize, kind: Kind<'a>) {
        let end = self.at;
        self.append_until(start, end, kind);
    }

    fn append_until(&mut self, start: usize, end: usize, kind: Kind<'a>) {
        if let Some(open) = self.stack.last_mut() {
            open.fragment.push(Node { start, end, kind });
        }
    }

    fn in_head(&self) -> bool {
        for open in self.stack.iter().rev() {
            if let OpenKind::Element(element) = &open.kind {
                if element.name == "svelte:head" {
                    return true;
                }
                if matches!(
                    element.element_type,
                    ElementType::Regular | ElementType::Component
                ) {
                    return false;
                }
            }
        }
        false
    }

    fn element(&mut self) -> Parsed<()> {
        let start = self.at;
        if self.eat("<!--") {
            let Some(length) = self.rest().find("-->") else {
                return self.error(start, "this comment is not closed");
            };
            let data = self.slice(self.at, self.at + length);
            self.at += length + 3;
            self.append(start, Kind::Comment(data));
            return Ok(());
        }
        if self.eat("</") {
            return self.closing_tag(start);
        }
        self.at += 1;
        let name = self.name(false);
        let valid = name
            .strip_prefix('!')
            .unwrap_or(name)
            .starts_with(char::is_alphabetic)
            || name.starts_with(['_', '$']);
        let Some(kind) = element_type(name, self.in_head()).filter(|_| valid) else {
            return self.error(start + 1, format!("`<{name}` is not a valid tag name"));
        };
        self.skip_space();
        let implied = matches!(
            self.stack.last(),
            Some(Open { kind: OpenKind::Element(parent), .. })
                if parent.element_type == ElementType::Regular && implied_end(parent.name, name)
        );
        if implied {
            self.close_element(start)?;
            if let Some(Open {
                kind: OpenKind::Element(parent),
                ..
            }) = self.stack.last()
                && parent.element_type == ElementType::Regular
                && implied_end(parent.name, name)
            {
                let message = format!("`<{}>` is not closed before `<{name}>`", parent.name);
                return self.error(start, message);
            }
        }
        let at_root = matches!(
            self.stack.last(),
            Some(Open {
                kind: OpenKind::Root,
                ..
            })
        );
        let mut element = Element {
            name,
            element_type: kind,
            this: None,
            attributes: Vec::new(),
            comments: Vec::new(),
            children: Vec::new(),
        };
        self.attributes(&mut element, at_root && matches!(name, "script" | "style"))?;
        if matches!(
            kind,
            ElementType::SvelteComponent | ElementType::SvelteElement
        ) {
            self.take_this(&mut element, start)?;
        }
        let self_closing = self.eat("/");
        self.expect(">")?;
        if self_closing || VOID_ELEMENTS.contains(&name) || name.starts_with('!') {
            return self.push_element(start, element);
        }
        match name {
            "script" | "style" => {
                let content_start = self.at;
                let Some((length, close)) = closing_tag_of(self.rest(), name) else {
                    return self.error(start, format!("`<{name}>` is not closed"));
                };
                self.at += length;
                let content = self.slice(content_start, self.at);
                self.at += close;
                if at_root {
                    if let Some(comment) = element.comments.first() {
                        return self.error(comment.start, "Svelte allows no comment in this tag");
                    }
                    let part = Part {
                        start,
                        end: self.at,
                        name,
                        attributes: element.attributes,
                        content,
                        comments: Vec::new(),
                    };
                    return self.push_part(part);
                }
                if !content.is_empty() {
                    element.children.push(Node {
                        start: content_start,
                        end: content_start + length,
                        kind: Kind::Text(content),
                    });
                }
                self.push_element(start, element)
            }
            "textarea" => {
                let mut end = self.at;
                let mut close = 0;
                loop {
                    if close == 0 || self.at > end {
                        let Some((length, found)) = closing_tag_of(self.rest(), name) else {
                            return self.error(start, "`<textarea>` is not closed");
                        };
                        end = self.at + length;
                        close = found;
                    }
                    let from = self.at;
                    let text = self.slice(from, end);
                    let text = text.get(..text.find('{').unwrap_or(text.len()));
                    let text = text.unwrap_or_default();
                    if !text.is_empty() {
                        self.at += text.len();
                        element.children.push(Node {
                            start: from,
                            end: self.at,
                            kind: Kind::Text(text),
                        });
                    }
                    if self.at == end {
                        break;
                    }
                    let from = self.at;
                    self.at += 1;
                    let code = self.braced()?;
                    element.children.push(Node {
                        start: from,
                        end: self.at,
                        kind: Kind::Expression(code),
                    });
                }
                self.at += close;
                self.push_element(start, element)
            }
            _ => self.open(start, OpenKind::Element(element)),
        }
    }

    fn push_part(&mut self, part: Part<'a>) -> Parsed<()> {
        let start = part.start;
        let is_module =
            part.attributes.iter().any(|attribute| {
                matches!(attribute.kind, AttributeKind::Named { name: "module", .. })
            }) || crate::tree::attribute_text(&part.attributes, "context") == Some("module");
        let slot = if part.name == "style" {
            &mut self.root.css
        } else if is_module {
            &mut self.root.module
        } else {
            &mut self.root.instance
        };
        if slot.is_some() {
            return self.error(
                start,
                format!("the page already has such a `<{}>`", part.name),
            );
        }
        *slot = Some(part);
        Ok(())
    }

    fn push_element(&mut self, start: usize, element: Element<'a>) -> Parsed<()> {
        if element.element_type == ElementType::Options && self.stack.len() == 1 {
            if self.root.options.is_some() {
                return self.error(start, "a second `<svelte:options>`");
            }
            self.root.options = Some(Node {
                start,
                end: self.at,
                kind: Kind::Element(Box::new(element)),
            });
            return Ok(());
        }
        self.append(start, Kind::Element(Box::new(element)));
        Ok(())
    }

    fn close_element(&mut self, end: usize) -> Parsed<()> {
        if let Some(Open {
            start,
            fragment,
            kind: OpenKind::Element(mut element),
        }) = self.stack.pop()
        {
            element.children = fragment;
            if element.element_type == ElementType::Options && self.stack.len() == 1 {
                if self.root.options.is_some() {
                    return self.error(start, "a second `<svelte:options>`");
                }
                if !element.children.iter().all(Node::is_blank_text) {
                    return self.error(start, "`<svelte:options>` cannot have content");
                }
                self.root.options = Some(Node {
                    start,
                    end,
                    kind: Kind::Element(Box::new(element)),
                });
            } else {
                self.append_until(start, end, Kind::Element(Box::new(element)));
            }
        }
        Ok(())
    }

    fn open(&mut self, start: usize, kind: OpenKind<'a>) -> Parsed<()> {
        if self.stack.len() > MAX_NESTING {
            let message = format!("nested more than {MAX_NESTING} levels deep, too deep to format");
            return self.error(start, message);
        }
        self.stack.push(Open {
            start,
            fragment: Vec::new(),
            kind,
        });
        Ok(())
    }

    fn closing_tag(&mut self, start: usize) -> Parsed<()> {
        let name = self.name(false);
        self.skip_space();
        self.expect(">")?;
        loop {
            match self.stack.last() {
                Some(Open {
                    kind: OpenKind::Element(element),
                    ..
                }) if element.name == name => {
                    self.close_element(self.at)?;
                    return Ok(());
                }
                Some(Open {
                    kind: OpenKind::Element(element),
                    ..
                }) if element.element_type == ElementType::Regular => self.close_element(start)?,
                _ => return self.error(start, format!("`</{name}>` closes nothing")),
            }
        }
    }

    fn name(&mut self, attribute: bool) -> &'a str {
        let rest = self.rest();
        let end = rest
            .find(|c: char| {
                is_js_space(c)
                    || matches!(c, '/' | '>')
                    || (attribute && matches!(c, '"' | '\'' | '='))
            })
            .unwrap_or(rest.len());
        self.at += end;
        rest.get(..end).unwrap_or_default()
    }

    fn braced(&mut self) -> Parsed<&'a str> {
        let start = self.at;
        let Some(scan) = scan(self.text, start) else {
            return self.error(start.saturating_sub(1), "this `{` is not closed");
        };
        self.at = scan.end + 1;
        Ok(trim(self.slice(start, scan.end)))
    }

    fn attributes(&mut self, element: &mut Element<'a>, is_static: bool) -> Parsed<()> {
        loop {
            self.skip_space();
            let start = self.at;
            let rest = self.rest();
            if rest.starts_with("//") {
                let end = rest.find('\n').unwrap_or(rest.len());
                self.at += end;
                element.comments.push(TagComment {
                    start,
                    end: self.at,
                    text: self.slice(start, self.at).trim_end_matches('\r'),
                    is_line: true,
                });
                continue;
            }
            if rest.starts_with("/*") {
                let Some(end) = rest.find("*/") else {
                    return self.error(start, "this comment is not closed");
                };
                self.at += end + 2;
                element.comments.push(TagComment {
                    start,
                    end: self.at,
                    text: self.slice(start, self.at),
                    is_line: false,
                });
                continue;
            }
            if rest.is_empty() || rest.starts_with(['/', '>']) {
                return Ok(());
            }
            let kind = self.attribute(start, is_static)?;
            element.attributes.push(Attribute {
                start,
                end: self.at,
                kind,
            });
        }
    }

    fn attribute(&mut self, start: usize, is_static: bool) -> Parsed<AttributeKind<'a>> {
        if self.eat("{") {
            self.skip_space();
            if after_word(self.rest(), "@attach").is_some() {
                self.at += "@attach".len();
                return Ok(AttributeKind::Attach(self.braced()?));
            }
            let code = self.braced()?;
            if let Some(code) = code.strip_prefix("...") {
                return Ok(AttributeKind::Spread(trim(code)));
            }
            if code.is_empty() {
                return self.error(start, "this attribute has no name");
            }
            if code.starts_with(['@', '#', ':']) {
                let first_line = code.lines().next().unwrap_or_default();
                return self.error(start, format!("`{{{first_line}` is not an attribute"));
            }
            return Ok(AttributeKind::Named {
                name: code,
                value: Value::Expression(code),
            });
        }
        let name = self.name(true);
        if name.is_empty() {
            return self.error(start, "expected an attribute name");
        }
        let after_name = self.at;
        self.skip_space();
        if !self.eat("=") {
            self.at = after_name;
            return Ok(AttributeKind::Named {
                name,
                value: Value::None,
            });
        }
        self.skip_space();
        let value = self.attribute_value(is_static)?;
        Ok(AttributeKind::Named { name, value })
    }

    fn attribute_value(&mut self, is_static: bool) -> Parsed<Value<'a>> {
        let start = self.at;
        let quote = match self.rest().chars().next() {
            Some(quote @ ('"' | '\'')) => {
                self.at += 1;
                Some(quote)
            }
            _ => None,
        };
        if self.rest().starts_with("/>") && quote.is_none() {
            self.at += 1;
            return Ok(Value::Chunks(vec![Chunk::Text("/")]));
        }
        let mut chunks = Vec::new();
        let mut text_start = self.at;
        loop {
            let Some(next) = self.rest().chars().next() else {
                return self.error(start, "this attribute value is not closed");
            };
            let done = match quote {
                Some(quote) => next == quote,
                None => {
                    is_js_space(next)
                        || matches!(next, '"' | '\'' | '=' | '<' | '>' | '`')
                        || (!is_static && self.rest().starts_with("/>"))
                }
            };
            if done || (next == '{' && !is_static) {
                if self.at > text_start {
                    chunks.push(Chunk::Text(self.slice(text_start, self.at)));
                }
                if done {
                    break;
                }
                self.at += 1;
                chunks.push(Chunk::Expression(self.braced()?));
                text_start = self.at;
            } else {
                self.at += next.len_utf8();
            }
        }
        if quote.is_some() {
            self.at += 1;
        }
        Ok(match chunks.as_slice() {
            [] if quote.is_none() => return self.error(start, "expected an attribute value"),
            [Chunk::Expression(code)] => Value::Expression(code),
            _ => Value::Chunks(chunks),
        })
    }

    fn take_this(&mut self, element: &mut Element<'a>, start: usize) -> Parsed<()> {
        let index = element.attributes.iter().position(|attribute| {
            matches!(attribute.kind, AttributeKind::Named { name: "this", .. })
        });
        let Some(index) = index else {
            return self.error(start, format!("`<{}>` needs a `this`", element.name));
        };
        let attribute = element.attributes.remove(index);
        let raw = self.slice(attribute.start, attribute.end);
        let raw = trim(raw.split_once('=').map_or("", |(_, value)| value));
        element.this = Some(match attribute.kind {
            AttributeKind::Named {
                value: Value::Expression(code),
                ..
            } => This::Expression(code),
            _ => This::Raw(raw),
        });
        Ok(())
    }

    fn tag(&mut self) -> Parsed<()> {
        let start = self.at;
        self.at += 1;
        let inside = self.at;
        self.skip_space();
        let rest = self.rest();
        if rest.starts_with('/') && !rest.starts_with("//") && !rest.starts_with("/*") {
            let Some(length) = rest.find('}') else {
                return self.error(start, "this `{` is not closed");
            };
            self.at += length + 1;
            let name = trim(self.slice(self.at - length, self.at - 1));
            return self.close_block(start, self.at, name);
        }
        if rest.starts_with(['#', ':', '@']) {
            let word = rest.get(1..).unwrap_or_default();
            let word = word.trim_start_matches(|c: char| c.is_ascii_lowercase());
            self.at += rest.len() - word.len();
            if rest.starts_with(":else") {
                self.skip_space();
                let _ = self.eat("if");
            }
        }
        let _ = self.braced()?;
        let code = trim(self.slice(inside, self.at - 1));
        if let Some(code) = code.strip_prefix('#') {
            return self.open_block(start, code);
        }
        if let Some(code) = code.strip_prefix(':') {
            return self.continue_block(start, trim(code));
        }
        if let Some(code) = code.strip_prefix('@') {
            let word = code.find(is_js_space).unwrap_or(code.len());
            let (name, code) = code.split_at_checked(word).unwrap_or((code, ""));
            let code = trim(code);
            let kind = match name {
                "html" => Kind::Tag(TagName::Html, code),
                "render" => Kind::Tag(TagName::Render, code),
                "const" => Kind::Tag(TagName::Const, code),
                "debug" => Kind::Debug(code),
                _ => return self.error(start, format!("`{{@{name}` is not a tag")),
            };
            self.append(start, kind);
            return Ok(());
        }
        if code.is_empty() {
            return self.error(start, "these braces hold no expression");
        }
        let is_declaration = ["let", "const"].iter().any(|word| {
            code.strip_prefix(word)
                .is_some_and(|rest| rest.starts_with(|c| is_js_space(c) || matches!(c, '{' | '[')))
        });
        self.append(
            start,
            if is_declaration {
                Kind::Declaration(code)
            } else {
                Kind::Expression(code)
            },
        );
        Ok(())
    }

    fn open_block(&mut self, start: usize, code: &'a str) -> Parsed<()> {
        let word = code.find(is_js_space).unwrap_or(code.len());
        let (name, code) = code.split_at_checked(word).unwrap_or((code, ""));
        let code = trim(code);
        if code.is_empty() {
            return self.error(start, format!("`{{#{name}}}` needs an expression"));
        }
        let kind = match name {
            "if" => OpenKind::If {
                branches: Vec::new(),
                test: code,
                in_else: false,
            },
            "each" => OpenKind::Each {
                each: each_header(code),
                in_fallback: false,
            },
            "await" => {
                let (block, branch) = await_header(code);
                OpenKind::Await { block, branch }
            }
            "key" => OpenKind::Key(code),
            "snippet" => OpenKind::Snippet(code),
            _ => return self.error(start, format!("`{{#{name}` is not a block")),
        };
        self.open(start, kind)
    }

    fn continue_block(&mut self, start: usize, code: &'a str) -> Parsed<()> {
        let first_line = code.lines().next().unwrap_or_default();
        let error = ParseError {
            message: format!("`{{:{first_line}` is not a branch of this block"),
            at: start,
        };
        let Some(open) = self.stack.last_mut() else {
            return Err(error);
        };
        match &mut open.kind {
            OpenKind::If {
                branches,
                test,
                in_else: in_else @ false,
            } => {
                let Some(rest) = code
                    .strip_prefix("else")
                    .filter(|rest| rest.starts_with("if") || !rest.starts_with(is_name))
                    .map(trim)
                else {
                    return Err(error);
                };
                branches.push((test, std::mem::take(&mut open.fragment)));
                match after_word(rest, "if") {
                    Some(code) if !trim(code).is_empty() => *test = trim(code),
                    None if rest.is_empty() => *in_else = true,
                    _ => return Err(error),
                }
                Ok(())
            }
            OpenKind::Each {
                each,
                in_fallback: in_fallback @ false,
            } if code == "else" => {
                each.children = std::mem::take(&mut open.fragment);
                *in_fallback = true;
                Ok(())
            }
            OpenKind::Await { block, branch } => {
                let (next, binding) = if let Some(rest) = after_word(code, "then") {
                    (Branch::Then, rest)
                } else if let Some(rest) = after_word(code, "catch") {
                    (Branch::Catch, rest)
                } else {
                    return Err(error);
                };
                let binding = Some(trim(binding)).filter(|binding| !binding.is_empty());
                let children = std::mem::take(&mut open.fragment);
                finish_branch(block, *branch, children);
                *branch = next;
                let taken = match next {
                    Branch::Then => {
                        block.value = binding;
                        block.then.is_some()
                    }
                    _ => {
                        block.error = binding;
                        block.catch.is_some()
                    }
                };
                if taken { Err(error) } else { Ok(()) }
            }
            _ => Err(error),
        }
    }

    fn close_block(&mut self, start: usize, end: usize, name: &str) -> Parsed<()> {
        let matches = match self.stack.last().map(|open| &open.kind) {
            Some(OpenKind::If { .. }) => name == "if",
            Some(OpenKind::Each { .. }) => name == "each",
            Some(OpenKind::Await { .. }) => name == "await",
            Some(OpenKind::Key(..)) => name == "key",
            Some(OpenKind::Snippet(..)) => name == "snippet",
            _ => false,
        };
        let Some(open) = self.stack.pop_if(|_| matches) else {
            return self.error(start, format!("`{{/{name}}}` closes nothing"));
        };
        let fragment = open.fragment;
        let kind = match open.kind {
            OpenKind::If {
                mut branches,
                test,
                in_else,
            } => {
                let mut otherwise = None;
                if in_else {
                    otherwise = Some(fragment);
                } else {
                    branches.push((test, fragment));
                }
                Kind::If(Box::new(If {
                    branches,
                    otherwise,
                }))
            }
            OpenKind::Each {
                mut each,
                in_fallback,
            } => {
                if in_fallback {
                    each.fallback = Some(fragment);
                } else {
                    each.children = fragment;
                }
                Kind::Each(Box::new(each))
            }
            OpenKind::Await { mut block, branch } => {
                finish_branch(&mut block, branch, fragment);
                Kind::Await(Box::new(block))
            }
            OpenKind::Key(code) => Kind::Key(code, fragment),
            OpenKind::Snippet(code) => Kind::Snippet(code, fragment),
            OpenKind::Root | OpenKind::Element(..) => {
                return self.error(start, "this closes nothing");
            }
        };
        self.append_until(open.start, end, kind);
        Ok(())
    }
}

fn finish_branch<'a>(block: &mut Await<'a>, branch: Branch, children: Vec<Node<'a>>) {
    match branch {
        Branch::Pending => block.pending = Some(children),
        Branch::Then => block.then = Some(children),
        Branch::Catch => block.catch = Some(children),
    }
}

fn closing_tag_of(text: &str, name: &str) -> Option<(usize, usize)> {
    let mut from = 0;
    loop {
        let at = from + text.get(from..)?.find("</")?;
        let after = text.get(at + 2..)?;
        if after
            .get(..name.len())
            .is_some_and(|found| found.eq_ignore_ascii_case(name))
            && let Some(rest) = after.get(name.len()..)
            && rest.starts_with(|c: char| is_js_space(c) || c == '>')
        {
            let close = rest.trim_start_matches(is_js_space);
            if close.starts_with('>') {
                return Some((at, 2 + name.len() + rest.len() - close.len() + 1));
            }
        }
        from = at + 2;
    }
}

fn each_header(code: &str) -> Each<'_> {
    let mut each = Each {
        expression: code,
        context: None,
        index: None,
        key: None,
        children: Vec::new(),
        fallback: None,
    };
    let Some(scan) = crate::scan::scan_all(code) else {
        return each;
    };
    let alias = scan.words.iter().rfind(|(_, word)| *word == Word::As);
    let after = alias.map_or(0, |(at, _)| at + 2);
    let key = scan
        .opens
        .iter()
        .rev()
        .find(|open| {
            code.ends_with(')')
                && **open > after
                && (alias.is_some() || scan.commas.iter().any(|comma| comma < *open))
        })
        .copied();
    let end = key.unwrap_or(code.len());
    each.key = key
        .and_then(|open| code.get(open + 1..code.len() - 1))
        .map(trim);
    let comma = scan
        .commas
        .iter()
        .rfind(|comma| **comma > after && **comma < end && !scan.type_commas.contains(comma))
        .copied();
    each.index = comma.and_then(|at| code.get(at + 1..end)).map(trim);
    let end = comma.unwrap_or(end);
    if let Some((at, _)) = alias {
        each.context = code.get(after..end).map(trim);
        each.expression = trim(code.get(..*at).unwrap_or_default());
    } else {
        each.expression = trim(code.get(..end).unwrap_or_default());
    }
    each
}

fn await_header(code: &str) -> (Await<'_>, Branch) {
    let word = crate::scan::scan_all(code).and_then(|scan| {
        scan.words
            .into_iter()
            .find(|(_, word)| matches!(word, Word::Then | Word::Catch))
    });
    let Some((at, word)) = word else {
        return (
            Await {
                expression: code,
                ..Await::default()
            },
            Branch::Pending,
        );
    };
    let expression = trim(code.get(..at).unwrap_or_default());
    let length = if word == Word::Then { 4 } else { 5 };
    let binding = code.get(at + length..).map(trim).filter(|b| !b.is_empty());
    if word == Word::Then {
        (
            Await {
                expression,
                value: binding,
                ..Await::default()
            },
            Branch::Then,
        )
    } else {
        (
            Await {
                expression,
                error: binding,
                ..Await::default()
            },
            Branch::Catch,
        )
    }
}
