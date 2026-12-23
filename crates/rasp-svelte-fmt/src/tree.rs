pub(crate) const BLOCK_ELEMENTS: [&str; 34] = [
    "address",
    "article",
    "aside",
    "blockquote",
    "dd",
    "details",
    "dialog",
    "div",
    "dl",
    "dt",
    "fieldset",
    "figcaption",
    "figure",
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
    "li",
    "main",
    "menu",
    "nav",
    "ol",
    "p",
    "pre",
    "section",
    "table",
    "ul",
];

pub(crate) const VOID_ELEMENTS: [&str; 14] = [
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source",
    "track", "wbr",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ElementType {
    Regular,
    Component,
    SvelteComponent,
    SvelteElement,
    SvelteWindow,
    SvelteBoundary,
    Options,
    Title,
    Other,
}

#[derive(Debug)]
pub(crate) struct Node<'a> {
    pub(crate) start: usize,
    pub(crate) end: usize,
    pub(crate) kind: Kind<'a>,
}

#[derive(Debug)]
pub(crate) enum Kind<'a> {
    Text(&'a str),
    Comment(&'a str),
    Element(Box<Element<'a>>),
    Part(Box<Part<'a>>),
    Expression(&'a str),
    Tag(TagName, &'a str),
    Debug(&'a str),
    Declaration(&'a str),
    If(Box<If<'a>>),
    Each(Box<Each<'a>>),
    Await(Box<Await<'a>>),
    Key(&'a str, Vec<Node<'a>>),
    Snippet(&'a str, Vec<Node<'a>>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TagName {
    Html,
    Render,
    Const,
}

#[derive(Debug)]
pub(crate) struct If<'a> {
    pub(crate) branches: Vec<(&'a str, Vec<Node<'a>>)>,
    pub(crate) otherwise: Option<Vec<Node<'a>>>,
}

#[derive(Debug)]
pub(crate) struct Each<'a> {
    pub(crate) expression: &'a str,
    pub(crate) context: Option<&'a str>,
    pub(crate) index: Option<&'a str>,
    pub(crate) key: Option<&'a str>,
    pub(crate) children: Vec<Node<'a>>,
    pub(crate) fallback: Option<Vec<Node<'a>>>,
}

#[derive(Debug, Default)]
pub(crate) struct Await<'a> {
    pub(crate) expression: &'a str,
    pub(crate) pending: Option<Vec<Node<'a>>>,
    pub(crate) value: Option<&'a str>,
    pub(crate) then: Option<Vec<Node<'a>>>,
    pub(crate) error: Option<&'a str>,
    pub(crate) catch: Option<Vec<Node<'a>>>,
}

#[derive(Debug)]
pub(crate) struct Element<'a> {
    pub(crate) name: &'a str,
    pub(crate) element_type: ElementType,
    pub(crate) this: Option<This<'a>>,
    pub(crate) attributes: Vec<Attribute<'a>>,
    pub(crate) comments: Vec<TagComment<'a>>,
    pub(crate) children: Vec<Node<'a>>,
}

#[derive(Debug)]
pub(crate) enum This<'a> {
    Expression(&'a str),
    Raw(&'a str),
}

#[derive(Debug)]
pub(crate) struct TagComment<'a> {
    pub(crate) start: usize,
    pub(crate) end: usize,
    pub(crate) text: &'a str,
    pub(crate) is_line: bool,
}

#[derive(Debug)]
pub(crate) struct Attribute<'a> {
    pub(crate) start: usize,
    pub(crate) end: usize,
    pub(crate) kind: AttributeKind<'a>,
}

#[derive(Debug)]
pub(crate) enum AttributeKind<'a> {
    Spread(&'a str),
    Attach(&'a str),
    Named { name: &'a str, value: Value<'a> },
}

#[derive(Debug)]
pub(crate) enum Value<'a> {
    None,
    Expression(&'a str),
    Chunks(Vec<Chunk<'a>>),
}

#[derive(Debug)]
pub(crate) enum Chunk<'a> {
    Text(&'a str),
    Expression(&'a str),
}

#[derive(Debug)]
pub(crate) struct Part<'a> {
    pub(crate) start: usize,
    pub(crate) end: usize,
    pub(crate) name: &'a str,
    pub(crate) attributes: Vec<Attribute<'a>>,
    pub(crate) content: &'a str,
    pub(crate) comments: Vec<(&'a str, bool)>,
}

#[derive(Debug, Default)]
pub(crate) struct Root<'a> {
    pub(crate) options: Option<Node<'a>>,
    pub(crate) module: Option<Part<'a>>,
    pub(crate) instance: Option<Part<'a>>,
    pub(crate) css: Option<Part<'a>>,
    pub(crate) children: Vec<Node<'a>>,
}

pub(crate) fn attribute_text<'a>(attributes: &[Attribute<'a>], wanted: &str) -> Option<&'a str> {
    let value = attributes
        .iter()
        .find_map(|attribute| match &attribute.kind {
            AttributeKind::Named { name, value } if *name == wanted => Some(value),
            _ => None,
        })?;
    match value {
        Value::Chunks(chunks) => chunks.iter().find_map(|chunk| match chunk {
            Chunk::Text(text) if !text.is_empty() => Some(*text),
            _ => None,
        }),
        _ => None,
    }
}

pub(crate) fn language<'a>(attributes: &[Attribute<'a>]) -> Option<&'a str> {
    let value =
        attribute_text(attributes, "lang").or_else(|| attribute_text(attributes, "type"))?;
    Some(value.strip_prefix("text/").unwrap_or(value))
}

pub(crate) fn holds_code(attributes: &[Attribute<'_>]) -> bool {
    let Some(kind) = attribute_text(attributes, "type") else {
        return true;
    };
    let kind = kind.split(';').next().unwrap_or_default().trim();
    let kind = kind.to_ascii_lowercase();
    let name = kind.strip_prefix("text/").unwrap_or(&kind);
    let name = name.strip_prefix("application/").unwrap_or(name);
    name.ends_with("json") || CODE_TYPES.contains(&name)
}

const CODE_TYPES: [&str; 11] = [
    "",
    "babel",
    "ecmascript",
    "importmap",
    "javascript",
    "jsx",
    "module",
    "ts",
    "tsx",
    "typescript",
    "x-javascript",
];

pub(crate) fn is_space(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\x0c' | '\r' | ' ')
}

pub(crate) fn is_blank(text: &str) -> bool {
    text.chars().all(is_space)
}

impl Node<'_> {
    pub(crate) fn is_blank_text(&self) -> bool {
        matches!(self.kind, Kind::Text(text) if is_blank(text))
    }

    pub(crate) fn starts_with_space(&self) -> bool {
        matches!(self.kind, Kind::Text(text) if text.starts_with(is_space))
    }

    pub(crate) fn ends_with_space(&self) -> bool {
        matches!(self.kind, Kind::Text(text) if text.ends_with(is_space))
    }

    pub(crate) fn starts_with_line_break(&self) -> bool {
        matches!(self.kind, Kind::Text(text) if starts_with_line_breaks(text, 1))
    }

    pub(crate) fn ends_with_line_breaks(&self, count: usize) -> bool {
        matches!(self.kind, Kind::Text(text) if ends_with_line_breaks(text, count))
    }

    pub(crate) fn trim_start(&mut self) {
        if let Kind::Text(text) = &mut self.kind {
            *text = text.trim_start_matches(is_space);
        }
    }

    pub(crate) fn trim_end(&mut self) {
        if let Kind::Text(text) = &mut self.kind {
            *text = text.trim_end_matches(is_space);
        }
    }
}

pub(crate) fn starts_with_line_breaks(text: &str, count: usize) -> bool {
    text.chars()
        .take_while(|c| is_space(*c))
        .filter(|c| *c == '\n')
        .count()
        >= count
}

pub(crate) fn ends_with_line_breaks(text: &str, count: usize) -> bool {
    text.chars()
        .rev()
        .take_while(|c| is_space(*c))
        .filter(|c| *c == '\n')
        .count()
        >= count
}
