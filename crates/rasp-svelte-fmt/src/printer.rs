use oxc_allocator::Allocator;
use oxc_formatter_core::FormatElement;

use crate::code;
use crate::doc::{Doc, EMPTY, dedent, group, indent, trim};
use crate::pattern;
use crate::scan::scan_all;
use crate::tree::{
    Attribute, AttributeKind, Await, BLOCK_ELEMENTS, Chunk, Each, Element, ElementType, If, Kind,
    Node, Part, Root, TagComment, TagName, This, VOID_ELEMENTS, Value, holds_code, is_blank,
    is_space, language, starts_with_line_breaks,
};
use crate::{Code, Embed, Section, Sensitivity, SvelteOptions};

pub(crate) struct Printer<'a, 'e> {
    pub(crate) allocator: &'a Allocator,
    pub(crate) text: &'a str,
    pub(crate) options: &'e SvelteOptions,
    pub(crate) embed: &'e Embed<'a, 'e>,
    pub(crate) always_plain: &'e crate::AlwaysPlain<'e>,
    pub(crate) typescript: bool,
    pub(crate) preserve_whitespace: bool,
    pub(crate) ignore_next: bool,
    pub(crate) embed_ignored: bool,
    pub(crate) ignore_range: bool,
}

#[derive(Clone, Copy)]
struct Place {
    pre: bool,
    top: bool,
    last_in_block: bool,
}

#[derive(Clone, Copy, Default)]
struct Js {
    single_line: bool,
    single_quote: bool,
}

fn block_breaks(text: &str) -> Vec<Doc<'_>> {
    let mut parts = Vec::new();
    for (index, line) in text.split('\n').enumerate() {
        if index > 0 {
            parts.push(Doc::Literalline);
        }
        parts.push(Doc::Text(line));
    }
    parts
}

fn has_comment(code: &str) -> bool {
    code.contains("//") || code.contains("/*")
}

fn has_line_comment(code: &str) -> bool {
    code.contains("//") && scan_all(code).is_none_or(|scan| scan.line_comments)
}

fn as_written(code: &str) -> Doc<'_> {
    let open_comment = scan_all(code).map_or_else(
        || code.lines().last().is_some_and(|line| line.contains("//")),
        |scan| scan.open_comment,
    );
    if open_comment {
        Doc::List(vec![Doc::Text(code), Doc::Hardline])
    } else {
        Doc::Text(code)
    }
}

fn whitespace(text: &str) -> Doc<'static> {
    match text.matches('\n').count() {
        0 if text.is_empty() => EMPTY,
        0 => Doc::Line,
        1 => Doc::Hardline,
        _ => Doc::List(vec![Doc::Hardline, Doc::Hardline]),
    }
}

fn words(text: &str) -> Vec<Doc<'_>> {
    let mut parts = Vec::new();
    for (index, word) in text
        .split(is_space)
        .enumerate()
        .filter(|(index, word)| *index == 0 || !word.is_empty())
    {
        if index > 0 {
            parts.push(Doc::Line);
        }
        if !word.is_empty() {
            parts.push(Doc::Text(word));
        }
    }
    if text.ends_with(is_space) {
        parts.push(Doc::Line);
    }
    if starts_with_line_breaks(text, 1)
        && let Some(first) = parts.first_mut()
    {
        *first = Doc::Hardline;
    }
    if starts_with_line_breaks(text, 2) {
        parts.insert(0, Doc::Hardline);
    }
    if crate::tree::ends_with_line_breaks(text, 1)
        && let Some(last) = parts.last_mut()
    {
        *last = Doc::Hardline;
    }
    if crate::tree::ends_with_line_breaks(text, 2) {
        parts.push(Doc::Hardline);
    }
    parts
}

fn comment(data: &str) -> Doc<'_> {
    group(Doc::List(vec![
        Doc::Text("<!--"),
        Doc::Text(data),
        Doc::Text("-->"),
    ]))
}

fn is_ignore(node: &Node<'_>, directive: &str) -> bool {
    matches!(node.kind, Kind::Comment(data) if data.trim() == directive)
}

fn unparenthesized(code: &str) -> &str {
    let mut code = code;
    while let Some(inner) = code.strip_prefix('(').and_then(|c| c.strip_suffix(')'))
        && scan_all(inner).is_some()
    {
        code = inner.trim();
    }
    code
}

fn blank_line_before(text: &str, at: usize) -> bool {
    let before = text.get(..at).unwrap_or_default();
    let before = before.trim_end_matches([' ', '\t']);
    before
        .strip_suffix('\n')
        .is_some_and(|before| before.trim_end_matches([' ', '\t']).ends_with('\n'))
}

impl<'a> Printer<'a, '_> {
    fn text(&self, text: &str) -> &'a str {
        self.allocator.alloc_str(text)
    }

    fn raw(&self, start: usize, end: usize) -> Doc<'a> {
        Doc::List(block_breaks(self.text.get(start..end).unwrap_or_default()))
    }

    fn formatted(&self, code: Code<'_>, text: &'a str) -> Option<Vec<FormatElement<'a>>> {
        let mut elements = (self.embed)(code, text)?;
        if matches!(code, Code::Expression { .. }) && has_comment(text) {
            elements.push(FormatElement::LineSuffixBoundary);
        }
        Some(elements)
    }

    fn js(&self, text: &'a str, js: Js) -> Doc<'a> {
        let code = Code::Expression {
            typescript: self.typescript,
            single_quote: js.single_quote,
        };
        match self.formatted(code, text) {
            Some(elements) if js.single_line => {
                Doc::Code(code::single_line(self.allocator, &elements))
            }
            Some(elements) => Doc::Code(elements),
            None => as_written(text),
        }
    }

    fn braced(&self, open: &'static str, text: &'a str) -> Doc<'a> {
        Doc::List(vec![
            Doc::Text(open),
            self.js(text, Js::default()),
            Doc::Text("}"),
        ])
    }

    fn header(&self, open: &'static str, text: &'a str) -> Doc<'a> {
        let js = Js {
            single_line: true,
            ..Js::default()
        };
        Doc::List(vec![Doc::Text(open), self.js(text, js), Doc::Text("}")])
    }

    fn pattern(&self, text: Option<&'a str>) -> Doc<'a> {
        let Some(text) = text else {
            return EMPTY;
        };
        let annotated = pattern::is_annotated(text);
        if !annotated && let Some(expanded) = pattern::expand(text) {
            return Doc::Text(self.text(&expanded));
        }
        let typescript = self.typescript;
        let function = Code::Expression {
            typescript,
            single_quote: false,
        };
        let pattern = self
            .formatted(function, self.text(&format!("({text}\n) => 0")))
            .and_then(|elements| {
                let mut elements = code::flat_line(&elements);
                let has_suffix = elements.iter().any(code::is_line_comment);
                (!has_suffix && code::strip_arrow(&mut elements)).then_some(Doc::Code(elements))
            });
        if pattern.is_some()
            && annotated
            && let Some(expanded) = pattern::expand(text)
        {
            return Doc::Text(self.text(&expanded));
        }
        Doc::List(vec![
            Doc::Text(" "),
            pattern.unwrap_or_else(|| as_written(text)),
        ])
    }

    fn report_unless_named(&self, code: &'a str) {
        if !pattern::is_identifier(code) {
            let typescript = self.typescript;
            let single_quote = false;
            _ = self.formatted(
                Code::Expression {
                    typescript,
                    single_quote,
                },
                code,
            );
        }
    }

    fn is_block(&self, node: &Node<'_>) -> bool {
        matches!(&node.kind, Kind::Element(element) if self.is_block_element(element))
    }

    fn is_block_element(&self, element: &Element<'_>) -> bool {
        element.element_type == ElementType::Regular
            && match self.options.whitespace_sensitivity {
                Sensitivity::Strict => false,
                Sensitivity::Ignore => true,
                Sensitivity::Css => BLOCK_ELEMENTS.contains(&element.name),
            }
    }

    fn is_inline(&self, node: &Node<'_>, pre: bool) -> bool {
        !pre && matches!(&node.kind, Kind::Element(element)
            if element.element_type == ElementType::Regular && !self.is_block_element(element))
    }

    pub(crate) fn root(&mut self, mut root: Root<'a>) -> Doc<'a> {
        attach_comments(&mut root);
        if self.preserve_whitespace {
            return self.in_place(root);
        }
        if self.options.sections.is_empty() {
            return self.unsorted(root);
        }
        let mut trails: [Option<Doc<'a>>; 4] = [None, None, None, None];
        let ends = [
            root.options.as_ref().map(|node| node.end),
            root.module.as_ref().map(|part| part.end),
            root.instance.as_ref().map(|part| part.end),
            root.css.as_ref().map(|part| part.end),
        ];
        let mut order: Vec<(usize, usize)> = ends
            .iter()
            .enumerate()
            .filter_map(|(index, end)| end.map(|end| (end, index)))
            .collect();
        order.sort_unstable_by(|a, b| b.cmp(a));
        for (end, index) in order {
            if let Some(slot) = trails.get_mut(index) {
                *slot = region_end(&mut root.children, end);
            }
        }
        let [options_trail, module_trail, instance_trail, css_trail] = trails;
        let mut scripts = Vec::new();
        for (part, trail) in [
            (root.module.take(), module_trail),
            (root.instance.take(), instance_trail),
        ] {
            if let Some(part) = part {
                scripts.push(with_trail(self.part(&part, true), trail));
            }
        }
        let styles = root
            .css
            .take()
            .map(|part| with_trail(self.part(&part, true), css_trail));
        let options = root.options.take().map(|node| {
            let leading = options_comment(&mut root.children, node.start);
            let mut doc = self.options_tag(node);
            if let Some(leading) = leading {
                doc = group(Doc::List(vec![leading, Doc::Hardline, doc]));
            }
            with_trail(doc, options_trail)
        });
        merge_text(self.allocator, &mut root.children);
        let markup = self.top_level(root.children);
        let mut sections = [
            (Section::Options, options.into_iter().collect::<Vec<_>>()),
            (Section::Scripts, scripts),
            (Section::Markup, markup.into_iter().collect()),
            (Section::Styles, styles.into_iter().collect()),
        ];
        let mut docs = Vec::new();
        for wanted in &self.options.sections {
            let parts = sections.iter_mut().find(|(section, _)| section == wanted);
            for part in parts
                .map(|(_, parts)| std::mem::take(parts))
                .into_iter()
                .flatten()
            {
                if !docs.is_empty() {
                    docs.push(Doc::Hardline);
                }
                docs.push(part);
            }
        }
        group(Doc::List(docs))
    }

    fn in_place(&mut self, root: Root<'a>) -> Doc<'a> {
        let mut parts: Vec<_> = [root.module, root.instance, root.css]
            .into_iter()
            .flatten()
            .collect();
        parts.sort_unstable_by_key(|part| part.start);
        let mut docs = Vec::new();
        let mut at = 0;
        for part in parts {
            docs.push(self.raw(at, part.start));
            docs.push(self.embedded_tag(
                part.name,
                &part.attributes,
                part.content,
                is_ignored(&part),
            ));
            at = part.end;
        }
        docs.push(self.raw(at, self.text.trim_end().len()));
        docs.push(Doc::Hardline);
        group(Doc::List(docs))
    }

    fn unsorted(&mut self, mut root: Root<'a>) -> Doc<'a> {
        let mut nodes = std::mem::take(&mut root.children);
        nodes.extend(root.options.take());
        for part in [root.module.take(), root.instance.take(), root.css.take()]
            .into_iter()
            .flatten()
        {
            nodes.push(Node {
                start: part.start,
                end: part.end,
                kind: Kind::Part(Box::new(part)),
            });
        }
        nodes.sort_by_key(|node| node.start);
        merge_text(self.allocator, &mut nodes);
        self.top_level(nodes).unwrap_or(EMPTY)
    }

    fn top_level(&mut self, mut nodes: Vec<Node<'a>>) -> Option<Doc<'a>> {
        if nodes.iter().all(Node::is_blank_text) {
            return None;
        }
        trim_children(&mut nodes);
        let place = Place {
            pre: false,
            top: true,
            last_in_block: false,
        };
        let mut output = vec![Doc::List(self.children(nodes, place, false))];
        trim(&mut output);
        if output
            .iter()
            .all(|doc| matches!(doc, Doc::List(parts) if parts.is_empty()))
        {
            return None;
        }
        output.push(Doc::Hardline);
        Some(group(Doc::List(output)))
    }

    fn part(&mut self, part: &Part<'a>, sorted: bool) -> Doc<'a> {
        let mut docs = Vec::new();
        for (data, blank_after) in &part.comments {
            docs.extend([Doc::Text("<!--"), Doc::Text(data), Doc::Text("-->")]);
            docs.push(Doc::Hardline);
            if *blank_after {
                docs.push(Doc::Hardline);
            }
        }
        docs.push(self.embedded_tag(part.name, &part.attributes, part.content, is_ignored(part)));
        if sorted {
            docs.push(Doc::Hardline);
        }
        Doc::List(docs)
    }

    fn embedded_tag(
        &mut self,
        name: &'a str,
        attributes: &[Attribute<'a>],
        content: &'a str,
        ignored: bool,
    ) -> Doc<'a> {
        let lang = language(attributes);
        let unsupported = lang
            .is_some_and(|l| matches!(l, "coffee" | "coffeescript" | "styl" | "stylus" | "sass"))
            || (name == "script" && !holds_code(attributes));
        let body = if unsupported || ignored {
            Self::raw_body(content)
        } else if content.is_empty() {
            EMPTY
        } else if content.trim().is_empty() {
            Doc::Hardline
        } else {
            let lang = lang.unwrap_or_default();
            let code = if name == "script" {
                if matches!(lang, "ts" | "typescript") {
                    Code::Script { typescript: true }
                } else if lang.ends_with("json") || lang.ends_with("importmap") {
                    Code::Json
                } else {
                    Code::Script { typescript: false }
                }
            } else {
                Code::Style(match lang {
                    "less" | "scss" => lang,
                    _ => "css",
                })
            };
            match self.formatted(code, content) {
                Some(mut elements) => {
                    while matches!(elements.last(), Some(FormatElement::Line(_))) {
                        let _ = elements.pop();
                    }
                    let body = Doc::List(vec![Doc::Hardline, Doc::Code(elements)]);
                    let body = if self.options.indent_script_and_style {
                        indent(body)
                    } else {
                        body
                    };
                    Doc::List(vec![body, Doc::Hardline])
                }
                None => Self::raw_body(content),
            }
        };
        let line = self.attribute_line(attributes.len(), false);
        let mut opening = Vec::new();
        for attribute in attributes {
            opening.push(if line { Doc::Hardline } else { Doc::Line });
            opening.push(self.attribute(attribute, ElementType::Other));
        }
        if !self.options.bracket_same_line {
            opening.push(dedent(Doc::Softline));
        }
        let opening = group(Doc::List(vec![
            Doc::Text("<"),
            Doc::Text(name),
            indent(group(Doc::List(opening))),
            Doc::Text(">"),
        ]));
        group(Doc::List(vec![
            opening,
            body,
            Doc::Text("</"),
            Doc::Text(name),
            Doc::Text(">"),
        ]))
    }

    fn raw_body(content: &str) -> Doc<'_> {
        if content.is_empty() {
            return EMPTY;
        }
        let blank_lead = |c: &char| matches!(c, '\t' | '\x0c' | '\r' | ' ');
        let mut body = content;
        if let Some(rest) = body
            .trim_start_matches(|c| blank_lead(&c))
            .strip_prefix('\n')
        {
            body = rest;
        }
        if let Some(rest) = body.trim_end_matches(|c| blank_lead(&c)).strip_suffix('\n') {
            body = rest;
        }
        let mut parts = vec![Doc::Literalline];
        parts.extend(block_breaks(body));
        parts.push(Doc::Hardline);
        Doc::List(parts)
    }

    const fn attribute_line(&self, attributes: usize, has_this: bool) -> bool {
        self.options.single_attribute_per_line && (attributes > 1 || (attributes > 0 && has_this))
    }

    fn options_tag(&mut self, node: Node<'a>) -> Doc<'a> {
        let attributes = match node.kind {
            Kind::Element(element) if !element.comments.is_empty() => {
                return Doc::List(vec![self.raw(node.start, node.end), Doc::Hardline]);
            }
            Kind::Element(element) => element.attributes,
            _ => Vec::new(),
        };
        let same_line = self.options.bracket_same_line;
        let hard = self.attribute_line(attributes.len(), false);
        let mut docs = Vec::new();
        for attribute in &attributes {
            docs.push(if hard { Doc::Hardline } else { Doc::Line });
            docs.push(self.attribute(attribute, ElementType::Other));
        }
        if !same_line {
            docs.push(dedent(Doc::Line));
        }
        group(Doc::List(vec![
            Doc::Text("<svelte:options"),
            indent(group(Doc::List(docs))),
            Doc::Text(if same_line { " " } else { "" }),
            Doc::Text("/>"),
            Doc::Hardline,
        ]))
    }

    fn children(&mut self, nodes: Vec<Node<'a>>, place: Place, in_block: bool) -> Vec<Doc<'a>> {
        if place.pre {
            return nodes
                .into_iter()
                .map(|node| self.node(node, place))
                .collect();
        }
        let mut nodes: Vec<Option<Node<'a>>> = nodes
            .into_iter()
            .filter(|node| !matches!(node.kind, Kind::Text("")))
            .map(Some)
            .collect();
        let count = nodes.len();
        let last_child = nodes
            .iter()
            .rposition(|node| node.as_ref().is_some_and(|node| !node.is_blank_text()));
        #[derive(Clone, Copy, Default)]
        struct Around {
            block: bool,
            inline: bool,
            text: bool,
            blank: bool,
            ends_with_space: bool,
            starts_with_line_break: bool,
        }
        let mut around: Vec<Around> = nodes
            .iter()
            .flatten()
            .map(|node| Around {
                block: self.is_block(node),
                inline: self.is_inline(node, place.pre),
                text: matches!(node.kind, Kind::Text(_)),
                blank: node.is_blank_text(),
                ends_with_space: node.ends_with_space(),
                starts_with_line_break: node.starts_with_line_break(),
            })
            .collect();
        let at = |around: &[Around], index: usize| around.get(index).copied();
        let mut docs = Vec::new();
        let mut pending_space = false;
        for index in 0..count {
            let Some(mut node) = nodes.get_mut(index).and_then(Option::take) else {
                continue;
            };
            let Some(current) = at(&around, index) else {
                continue;
            };
            let previous = index.checked_sub(1).and_then(|index| at(&around, index));
            let next = at(&around, index + 1);
            let place = Place {
                last_in_block: in_block && Some(index) == last_child,
                ..place
            };
            if current.text {
                pending_space = false;
                if let (Some(previous), Some(next)) = (previous, next) {
                    let joins_previous = node.starts_with_space()
                        && !current.blank
                        && !current.starts_with_line_break;
                    if joins_previous && (previous.inline || previous.block) {
                        node.trim_start();
                    }
                    if joins_previous && previous.inline {
                        let last = docs.pop().unwrap_or(EMPTY);
                        docs.push(group(Doc::List(vec![last, Doc::Line])));
                    }
                    if node.ends_with_space()
                        && (next.inline && !node.ends_with_line_breaks(1)
                            || next.block && !node.ends_with_line_breaks(2))
                    {
                        pending_space = !previous.block || !current.blank;
                        node.trim_end();
                    }
                }
                if let Some(around) = around.get_mut(index) {
                    around.ends_with_space = node.ends_with_space();
                }
                docs.push(self.node(node, place));
            } else if current.block {
                if previous.is_some_and(|previous| {
                    !previous.block
                        && (!previous.text || pending_space || !previous.ends_with_space)
                }) {
                    if let Some(Doc::List(parts)) = docs.last_mut()
                        && let Some(Doc::Text(text)) = parts.last_mut()
                    {
                        *text = text.trim_end_matches([' ', '\t']);
                    }
                    docs.push(Doc::Softline);
                }
                docs.push(self.node(node, place));
                if next.is_some_and(|next| {
                    !next.text
                        || ((!next.blank
                            || at(&around, index + 2).is_some_and(|after| after.inline))
                            && !next.starts_with_line_break)
                }) {
                    docs.push(Doc::Softline);
                }
                pending_space = false;
            } else if current.inline {
                let doc = self.node(node, place);
                docs.push(if pending_space {
                    group(Doc::List(vec![Doc::Line, doc]))
                } else {
                    doc
                });
                pending_space = false;
            } else {
                docs.push(self.node(node, place));
                pending_space = false;
            }
        }
        if count > 1 && around.iter().any(|around| around.block) {
            docs.push(Doc::BreakParent);
        }
        self.embed_ignored = false;
        docs
    }

    fn block_children(&mut self, mut nodes: Vec<Node<'a>>, place: Place) -> Doc<'a> {
        let (Some(first), Some(last)) = (nodes.first(), nodes.last()) else {
            return EMPTY;
        };
        if place.pre {
            return indent(Doc::List(self.children(nodes, place, false)));
        }
        let start_line = first.starts_with_line_break();
        let end_line = last.ends_with_line_breaks(1);
        let line = |has_space: bool| {
            if !has_space {
                EMPTY
            } else if start_line || end_line {
                Doc::Hardline
            } else {
                Doc::Line
            }
        };
        let start = line(first.starts_with_space());
        let end = line(last.ends_with_space());
        if let Some(first) = nodes.first_mut() {
            first.trim_start();
        }
        if let Some(last) = nodes.last_mut() {
            last.trim_end();
        }
        let children = self.children(nodes, place, false);
        Doc::List(vec![
            indent(Doc::List(vec![start, group(Doc::List(children))])),
            end,
        ])
    }

    fn node(&mut self, node: Node<'a>, place: Place) -> Doc<'a> {
        let ignores =
            self.ignore_next || (self.ignore_range && !is_ignore(&node, "prettier-ignore-end"));
        let is_embed = matches!(&node.kind, Kind::Element(element)
            if element.element_type == ElementType::Regular
                && matches!(element.name, "script" | "style"));
        if !is_embed && !node.is_blank_text() {
            self.embed_ignored = is_ignore(&node, "prettier-ignore");
        }
        if ignores && !node.is_blank_text() && (self.ignore_range || !is_embed) {
            self.ignore_next = false;
            return match node.kind {
                Kind::Text(text) => Doc::List(block_breaks(text)),
                _ if place.pre => self.raw(node.start, node.end),
                _ => {
                    let written = self.text.get(node.start..node.end).unwrap_or_default();
                    Doc::List(block_breaks(written.trim_end_matches(is_space)))
                }
            };
        }
        let inner = Place {
            top: false,
            last_in_block: false,
            ..place
        };
        let is_end = |node: &Node<'_>| is_ignore(node, "prettier-ignore-end");
        match node.kind {
            Kind::Text(text) if place.pre => Doc::List(block_breaks(text)),
            Kind::Text(text) if is_blank(text) => whitespace(text),
            Kind::Text(text) => Doc::Fill(words(text)),
            Kind::Comment(data) => {
                if place.top && is_ignore(&node, "prettier-ignore-start") {
                    self.ignore_range = true;
                } else if place.top && is_end(&node) {
                    self.ignore_range = false;
                } else if is_ignore(&node, "prettier-ignore") {
                    self.ignore_next = true;
                }
                comment(data)
            }
            Kind::Element(element) => self.element(node.start, node.end, *element, place),
            Kind::Part(part) => self.part(&part, false),
            Kind::Expression(code) if place.pre && has_line_comment(code) => {
                self.raw(node.start, node.end)
            }
            Kind::Expression(code) => self.braced("{", code),
            Kind::Tag(TagName::Html, code) => self.braced("{@html ", code),
            Kind::Tag(TagName::Render, code) => self.braced("{@render ", code),
            Kind::Tag(TagName::Const, code) => self.constant(code),
            Kind::Declaration(code) => {
                let typescript = self.typescript;
                let doc = self
                    .formatted(Code::Script { typescript }, code)
                    .map(|mut elements| {
                        while matches!(elements.last(), Some(FormatElement::Line(_))) {
                            let _ = elements.pop();
                        }
                        code::strip_semicolon(&mut elements);
                        elements.push(FormatElement::LineSuffixBoundary);
                        Doc::Code(elements)
                    });
                Doc::List(vec![
                    Doc::Text("{"),
                    doc.unwrap_or_else(|| as_written(code)),
                    Doc::Text("}"),
                ])
            }
            Kind::Debug(code) => {
                let names: Vec<&str> = code.split(',').map(str::trim).collect();
                if !names.iter().all(|name| pattern::is_identifier(name)) && !code.is_empty() {
                    self.report_unless_named(code);
                    return Doc::List(vec![
                        Doc::Text("{@debug "),
                        as_written(code.trim()),
                        Doc::Text("}"),
                    ]);
                }
                let names = names.join(", ");
                let space = if names.is_empty() { "" } else { " " };
                Doc::Text(self.text(&format!("{{@debug{space}{names}}}")))
            }
            Kind::If(block) => {
                let mut docs = self.if_block(*block, inner);
                docs.push(Doc::Text("{/if}"));
                docs.push(Doc::BreakParent);
                group(Doc::List(docs))
            }
            Kind::Each(each) => self.each(*each, inner),
            Kind::Await(block) => self.awaited(*block, inner),
            Kind::Key(code, children) => {
                let header = self.header("{#key ", code);
                let children = self.block_children(children, inner);
                group(Doc::List(vec![
                    header,
                    children,
                    Doc::Text("{/key}"),
                    Doc::BreakParent,
                ]))
            }
            Kind::Snippet(code, children) => {
                let typescript = self.typescript;
                let function = self.text(&format!("function {code} {{}}"));
                let signature = self
                    .formatted(Code::Script { typescript }, function)
                    .and_then(|mut elements| {
                        code::strip_function(&mut elements).then_some(Doc::Code(elements))
                    })
                    .unwrap_or_else(|| as_written(code));
                Doc::List(vec![
                    Doc::Text("{#snippet "),
                    signature,
                    Doc::Text("}"),
                    self.block_children(children, inner),
                    Doc::Text("{/snippet}"),
                ])
            }
        }
    }

    fn constant(&self, code: &'a str) -> Doc<'a> {
        if pattern::is_annotated(code) {
            let typescript = self.typescript;
            let statement = self.text(&format!("const {code}"));
            _ = self.formatted(Code::Script { typescript }, statement);
            return Doc::List(vec![
                Doc::Text("{@const "),
                as_written(code),
                Doc::Text("}"),
            ]);
        }
        let kind = Code::Expression {
            typescript: self.typescript,
            single_quote: false,
        };
        let doc = self.formatted(kind, code).map_or_else(
            || as_written(code),
            |mut elements| {
                code::strip_parens(&mut elements);
                Doc::Code(elements)
            },
        );
        Doc::List(vec![Doc::Text("{@const "), doc, Doc::Text("}")])
    }

    fn if_block(&mut self, block: If<'a>, place: Place) -> Vec<Doc<'a>> {
        let mut docs = Vec::new();
        for (index, (test, children)) in block.branches.into_iter().enumerate() {
            let open = if index == 0 { "{#if " } else { "{:else if " };
            docs.push(self.header(open, test));
            docs.push(self.block_children(children, place));
        }
        if let Some(children) = block.otherwise {
            docs.push(Doc::Text("{:else}"));
            docs.push(self.block_children(children, place));
        }
        docs
    }

    fn each(&mut self, each: Each<'a>, place: Place) -> Doc<'a> {
        let js = Js {
            single_line: true,
            ..Js::default()
        };
        let expression = if each.context.is_none() && each.expression.contains("//") {
            as_written(each.expression)
        } else {
            self.js(each.expression, js)
        };
        let mut docs = vec![Doc::Text("{#each "), expression];
        if each.context.is_some() {
            docs.push(Doc::Text(" as"));
            docs.push(self.pattern(each.context));
        }
        if let Some(index) = each.index {
            self.report_unless_named(index);
            docs.extend([Doc::Text(", "), as_written(index)]);
        }
        if let Some(key) = each.key {
            docs.extend([Doc::Text(" ("), self.js(key, js), Doc::Text(")")]);
        }
        docs.push(Doc::Text("}"));
        docs.push(self.block_children(each.children, place));
        if let Some(fallback) = each.fallback {
            docs.push(Doc::Text("{:else}"));
            docs.push(self.block_children(fallback, place));
        }
        docs.push(Doc::Text("{/each}"));
        docs.push(Doc::BreakParent);
        group(Doc::List(docs))
    }

    fn awaited(&mut self, block: Await<'a>, place: Place) -> Doc<'a> {
        let js = Js {
            single_line: true,
            ..Js::default()
        };
        let keeps_blanks = place.pre;
        let filled = |nodes: &Option<Vec<Node<'a>>>| {
            nodes.as_ref().is_some_and(|nodes| {
                nodes.iter().any(|node| {
                    !node.is_blank_text() || keeps_blanks && !matches!(node.kind, Kind::Text(""))
                })
            })
        };
        let has_pending = filled(&block.pending);
        let destructures = block
            .value
            .is_some_and(|value| !pattern::is_identifier(value));
        let has_then = filled(&block.then) || block.then.is_some() && destructures;
        let expression = self.js(block.expression, js);
        let value = self.pattern(block.value);
        let error = self.pattern(block.error);
        let open = Doc::Text("{#await ");
        let end = Doc::Text("}");
        let mut docs = Vec::new();
        let mut catch = block.catch;
        if !has_pending && has_then {
            docs.push(group(Doc::List(vec![
                open,
                expression,
                Doc::Text(" then"),
                value,
                end,
            ])));
            docs.push(self.block_children(block.then.unwrap_or_default(), place));
        } else if !has_pending && let Some(children) = catch.take() {
            docs.push(group(Doc::List(vec![
                open,
                expression,
                Doc::Text(" catch"),
                error,
                end,
            ])));
            docs.push(self.block_children(children, place));
            docs.push(Doc::Text("{/await}"));
            return group(Doc::List(docs));
        } else {
            docs.push(group(Doc::List(vec![open, expression, end])));
            if has_pending {
                docs.push(self.block_children(block.pending.unwrap_or_default(), place));
            }
            if has_then {
                docs.push(group(Doc::List(vec![
                    Doc::Text("{:then"),
                    value,
                    Doc::Text("}"),
                ])));
                docs.push(self.block_children(block.then.unwrap_or_default(), place));
            }
        }
        if let Some(children) = catch {
            docs.push(group(Doc::List(vec![
                Doc::Text("{:catch"),
                error,
                Doc::Text("}"),
            ])));
            docs.push(self.block_children(children, place));
        }
        docs.push(Doc::Text("{/await}"));
        group(Doc::List(docs))
    }

    fn element(&mut self, start: usize, end: usize, element: Element<'a>, place: Place) -> Doc<'a> {
        let keeps_no_comments = element.element_type == ElementType::Options
            || (element.element_type == ElementType::Regular
                && matches!(element.name, "script" | "style"));
        if keeps_no_comments && !element.comments.is_empty() {
            return self.raw(start, end);
        }
        if element.element_type == ElementType::Options {
            let node = Node {
                start,
                end,
                kind: Kind::Element(Box::new(element)),
            };
            let mut doc = self.options_tag(node);
            if let Doc::Group(contents) = &mut doc
                && let Doc::List(parts) = contents.as_mut()
            {
                let _ = parts.pop();
            }
            return doc;
        }
        let regular = element.element_type == ElementType::Regular;
        if regular && matches!(element.name, "script" | "style") {
            let content = match element.children.first() {
                Some(Node {
                    kind: Kind::Text(text),
                    ..
                }) => *text,
                _ => "",
            };
            self.ignore_next = false;
            let ignored = std::mem::take(&mut self.embed_ignored);
            return self.embedded_tag(element.name, &element.attributes, content, ignored);
        }
        let name = element.name;
        let opens_pre =
            regular && (name.eq_ignore_ascii_case("pre") || name.eq_ignore_ascii_case("textarea"));
        let pre = place.pre || opens_pre;
        let is_block = self.is_block_element(&element);
        let is_inline = regular && !is_block && !pre;
        let supported = !(name == "template"
            && language(&element.attributes).is_some_and(|l| {
                matches!(
                    l,
                    "coffee" | "coffeescript" | "styl" | "stylus" | "sass" | "pug"
                )
            }));
        let is_empty = element.children.iter().all(|node| {
            let Kind::Text(text) = node.kind else {
                return false;
            };
            text.is_empty() || (opens_pre && text == "\n") || (!pre && is_blank(text))
        });
        let doctype = name.starts_with('!');
        let source = self.text.as_bytes();
        let self_closed = end >= 2 && source.get(end - 2) == Some(&b'/');
        let self_closing = is_empty
            && (self_closed
                || element.element_type == ElementType::SvelteWindow
                || VOID_ELEMENTS.contains(&name)
                || doctype);
        let same_line = self.options.bracket_same_line;
        let hard = self.attribute_line(element.attributes.len(), element.this.is_some());
        let line = || if hard { Doc::Hardline } else { Doc::Line };
        let mut attributes = Vec::new();
        if let Some(this) = &element.this {
            attributes.push(line());
            attributes.push(match this {
                This::Expression(code) => self.braced("this={", code),
                This::Raw(raw) => Doc::List(vec![Doc::Text("this="), Doc::Text(raw)]),
            });
        }
        let has_attributes = !element.attributes.is_empty() || !element.comments.is_empty();
        let mut comments = element.comments.iter().peekable();
        let mut ends_in_line_comment = false;
        let mut suffixed = false;
        let last = element.attributes.len().saturating_sub(1);
        for (index, attribute) in element.attributes.iter().enumerate() {
            attributes.push(line());
            while let Some(comment) = comments.next_if(|c| c.start < attribute.start) {
                self.leading_comment(comment, &mut attributes);
            }
            attributes.push(self.attribute(attribute, element.element_type));
            if index == last {
                for comment in comments.by_ref() {
                    suffixed = self.trailing_comment(comment, suffixed, &mut attributes);
                    ends_in_line_comment = comment.is_line;
                }
            }
        }
        for comment in comments {
            attributes.push(Doc::Line);
            attributes.push(Doc::Text(comment.text));
            ends_in_line_comment = comment.is_line;
            if comment.is_line {
                attributes.push(Doc::BreakParent);
            }
        }
        if ends_in_line_comment {
            attributes.push(dedent(Doc::Hardline));
        }
        let flush = || {
            if suffixed {
                Doc::Code(vec![FormatElement::LineSuffixBoundary])
            } else {
                EMPTY
            }
        };
        if self_closing {
            if !(same_line || doctype || ends_in_line_comment) {
                attributes.push(dedent(Doc::Line));
            }
            let space = same_line && !doctype && !suffixed && !ends_in_line_comment;
            return group(Doc::List(vec![
                Doc::Text("<"),
                Doc::Text(name),
                indent(group(Doc::List(attributes))),
                flush(),
                Doc::Text(if space { " " } else { "" }),
                Doc::Text(if doctype { ">" } else { "/>" }),
            ]));
        }
        let mut children = element.children;
        let first = children.first();
        let last = children.last();
        let edges_matter = self.options.whitespace_sensitivity == Sensitivity::Strict
            || element.element_type == ElementType::Title
            || pre;
        let hugs = |touches: bool| {
            if !supported {
                true
            } else if element.element_type == ElementType::SvelteBoundary || is_block {
                false
            } else if children.is_empty() {
                true
            } else {
                self.options.whitespace_sensitivity != Sensitivity::Ignore
                    && edges_matter
                    && touches
            }
        };
        let hug_start = hugs(first.is_some_and(|node| !node.starts_with_space()));
        let hug_end = hugs(last.is_some_and(|node| !node.ends_with_space()));
        let first_starts_with_space = first.is_some_and(Node::starts_with_space);
        let first_breaks = first.is_some_and(Node::starts_with_line_break);
        let last_ends_with_space = last.is_some_and(Node::ends_with_space);
        let first_is_text = matches!(
            first,
            Some(Node {
                kind: Kind::Text(_),
                ..
            })
        );
        let several = children.len() > 1;
        if !(ends_in_line_comment || (hug_start && !is_empty))
            && !same_line
            && !pre
            && (has_attributes || element.this.is_some())
        {
            attributes.push(dedent(Doc::Softline));
        }
        let mut opening = vec![
            Doc::Text("<"),
            Doc::Text(name),
            indent(group(Doc::List(attributes))),
        ];
        let allocator = self.allocator;
        let close = |end: &str| -> &'a str { allocator.alloc_str(&format!("</{name}{end}")) };
        let inner = Place {
            pre,
            top: false,
            last_in_block: false,
        };
        if !supported && !is_empty {
            let raw = match (first, last) {
                (Some(first), Some(last)) => self.text.get(first.start..last.end),
                _ => None,
            };
            let raw = raw.unwrap_or_default();
            let raw = if starts_with_line_breaks(raw, 1) {
                raw.split_once('\n').map_or(raw, |(_, rest)| rest)
            } else {
                raw
            };
            let raw = if crate::tree::ends_with_line_breaks(raw, 1) {
                raw.rsplit_once('\n').map_or(raw, |(rest, _)| rest)
            } else {
                raw
            };
            let mut body = vec![Doc::Literalline];
            body.extend(block_breaks(raw));
            body.push(Doc::Hardline);
            opening.push(flush());
            opening.push(Doc::Text(">"));
            opening.push(group(Doc::List(body)));
            opening.push(Doc::Text(close(">")));
            return group(Doc::List(opening));
        }
        let omit_softline = same_line && (!self.hugs_next(end) || place.last_in_block);
        let empty_body = || {
            if is_inline && first_starts_with_space {
                Doc::Line
            } else if same_line && !pre {
                Doc::Softline
            } else {
                EMPTY
            }
        };
        if hug_start && hug_end {
            let body = if is_empty {
                empty_body()
            } else {
                self.body(children, inner, is_block)
            };
            let hugged = Doc::List(vec![
                if ends_in_line_comment {
                    EMPTY
                } else {
                    Doc::Softline
                },
                group(Doc::List(vec![
                    flush(),
                    Doc::Text(">"),
                    body,
                    Doc::Text(close("")),
                ])),
            ]);
            opening.push(if is_empty {
                group(hugged)
            } else {
                group(indent(hugged))
            });
            if !((is_empty && !same_line) || omit_softline) {
                opening.push(Doc::Softline);
            }
            opening.push(Doc::Text(">"));
            return group(Doc::List(opening));
        }
        let mut before = if pre { EMPTY } else { Doc::Softline };
        let mut after = if pre { EMPTY } else { Doc::Softline };
        if !pre {
            let mut both = false;
            if !hug_start && first_is_text {
                if first_breaks && several && (!is_inline || last_ends_with_space) {
                    before = Doc::Hardline;
                    after = Doc::Hardline;
                    both = true;
                } else if is_inline && first_starts_with_space {
                    before = Doc::Line;
                }
                if let Some(first) = children.first_mut() {
                    first.trim_start();
                }
            }
            let last_ends_with_space = children.last().is_some_and(Node::ends_with_space);
            if !hug_end {
                if is_inline && !both && last_ends_with_space {
                    after = Doc::Line;
                }
                if let Some(last) = children.last_mut() {
                    last.trim_end();
                }
            }
        }
        if hug_start {
            let body = self.body(children, inner, is_block);
            opening.push(indent(Doc::List(vec![
                if ends_in_line_comment {
                    EMPTY
                } else {
                    Doc::Softline
                },
                group(Doc::List(vec![flush(), Doc::Text(">"), body])),
            ])));
            opening.push(after);
            opening.push(Doc::Text(close(">")));
            return group(Doc::List(opening));
        }
        opening.push(flush());
        opening.push(Doc::Text(">"));
        if hug_end {
            let body = self.body(children, inner, is_block);
            opening.push(indent(Doc::List(vec![
                before,
                group(Doc::List(vec![body, Doc::Text(close(""))])),
            ])));
            if !omit_softline {
                opening.push(Doc::Softline);
            }
            opening.push(Doc::Text(">"));
            return group(Doc::List(opening));
        }
        if is_empty {
            opening.push(empty_body());
            opening.push(Doc::Text(close(">")));
            return group(Doc::List(opening));
        }
        let body = self.body(children, inner, is_block);
        opening.push(indent(Doc::List(vec![before, body])));
        opening.push(after);
        opening.push(Doc::Text(close(">")));
        group(Doc::List(opening))
    }

    fn body(&mut self, children: Vec<Node<'a>>, place: Place, in_block: bool) -> Doc<'a> {
        Doc::List(self.children(children, place, in_block))
    }

    fn hugs_next(&self, end: usize) -> bool {
        self.text
            .get(end..)
            .is_some_and(|rest| !rest.is_empty() && !rest.starts_with(is_space))
    }

    fn leading_comment(&self, comment: &TagComment<'a>, docs: &mut Vec<Doc<'a>>) {
        docs.push(Doc::Text(comment.text));
        let after = self.text.get(comment.end..).unwrap_or_default();
        let before = self.text.get(..comment.start).unwrap_or_default();
        let after = after.trim_start_matches([' ', '\t']);
        let breaks_after = after.starts_with('\n');
        docs.push(if comment.is_line {
            Doc::Hardline
        } else if !breaks_after {
            Doc::Text(" ")
        } else if before.trim_end_matches([' ', '\t']).ends_with('\n') {
            Doc::Hardline
        } else {
            Doc::Line
        });
        if after
            .strip_prefix('\n')
            .is_some_and(|rest| rest.trim_start_matches([' ', '\t']).starts_with('\n'))
        {
            docs.push(Doc::Hardline);
        }
    }

    fn trailing_comment(
        &self,
        comment: &TagComment<'a>,
        suffixed: bool,
        docs: &mut Vec<Doc<'a>>,
    ) -> bool {
        let before = self.text.get(..comment.start).unwrap_or_default();
        let on_own_line = before.trim_end_matches([' ', '\t']).ends_with('\n');
        if on_own_line || (suffixed && comment.is_line) {
            let blank = blank_line_before(self.text, comment.start);
            docs.push(Doc::LineSuffix(Box::new(Doc::List(vec![
                Doc::Hardline,
                if blank { Doc::Hardline } else { EMPTY },
                Doc::Text(comment.text),
            ]))));
            return true;
        }
        let printed = Doc::List(vec![Doc::Text(" "), Doc::Text(comment.text)]);
        if comment.is_line || suffixed {
            docs.push(Doc::LineSuffix(Box::new(printed)));
            if comment.is_line {
                docs.push(Doc::BreakParent);
            }
            return true;
        }
        docs.push(printed);
        false
    }

    fn attribute(&mut self, attribute: &Attribute<'a>, owner: ElementType) -> Doc<'a> {
        let regular = owner == ElementType::Regular;
        let (name, value) = match &attribute.kind {
            AttributeKind::Spread(code) => return self.braced("{...", code),
            AttributeKind::Attach(code) => return self.braced("{@attach ", code),
            AttributeKind::Named { name, value } => (*name, value),
        };
        let written = self.text.get(attribute.start..attribute.end);
        if let (Value::Expression(code), Some(written)) = (value, written)
            && written.starts_with('{')
            && !pattern::is_identifier(name)
        {
            self.report_unless_named(code);
            return Doc::Text(written);
        }
        if name == "class"
            && matches!(owner, ElementType::Regular | ElementType::SvelteElement)
            && let Value::Expression(code) = value
            && written.is_some_and(has_quoted_value)
            && !(self.always_plain)(code)
        {
            let chunks = Value::Chunks(vec![Chunk::Expression(code)]);
            return self.quoted(name, &chunks, regular);
        }
        let (kind, rest) = name.split_once(':').unwrap_or(("", name));
        let shorthand = self.options.allow_shorthand;
        match kind {
            "bind" | "class" | "on" | "use" | "animate" | "let" | "in" | "out" | "transition" => {
                let bare = rest.split('|').next().unwrap_or(rest);
                let Value::Expression(code) = value else {
                    return match value {
                        Value::None if !shorthand && matches!(kind, "bind" | "class") => {
                            Doc::Text(self.text(&format!("{name}={{{bare}}}")))
                        }
                        Value::None => Doc::Text(name),
                        Value::Expression(_) | Value::Chunks(_) => {
                            self.quoted(name, value, regular)
                        }
                    };
                };
                let same = unparenthesized(code) == bare;
                let collapses = match kind {
                    "bind" | "class" => shorthand,
                    "let" => true,
                    _ => false,
                };
                if same && collapses && pattern::is_identifier(bare) {
                    return Doc::Text(name);
                }
                if kind == "bind" {
                    return self.binding(name, code);
                }
                Doc::List(vec![Doc::Text(name), self.braced("={", code)])
            }
            "style" => {
                let bare = rest.split('|').next().unwrap_or(rest);
                match value {
                    Value::None if shorthand => Doc::Text(name),
                    Value::Expression(code)
                        if unparenthesized(code) == bare
                            && pattern::is_identifier(bare)
                            && shorthand =>
                    {
                        Doc::Text(name)
                    }
                    Value::None => Doc::Text(self.text(&format!("{name}={{{bare}}}"))),
                    _ => self.quoted(name, value, regular),
                }
            }
            _ => match value {
                Value::Expression(code)
                    if unparenthesized(code) == name && pattern::is_identifier(name) =>
                {
                    Doc::Text(self.text(&if shorthand {
                        format!("{{{name}}}")
                    } else {
                        format!("{name}={{{name}}}")
                    }))
                }
                Value::None => Doc::Text(name),
                _ => self.quoted(name, value, regular),
            },
        }
    }

    fn binding(&self, name: &'a str, code: &'a str) -> Doc<'a> {
        let kind = Code::Expression {
            typescript: self.typescript,
            single_quote: false,
        };
        let sequence = scan_all(unparenthesized(code)).is_some_and(|scan| !scan.commas.is_empty());
        let contents = self.formatted(kind, code).map_or_else(
            || as_written(code),
            |mut elements| {
                if sequence {
                    code::strip_parens(&mut elements);
                }
                Doc::Code(elements)
            },
        );
        Doc::List(vec![
            Doc::Text(name),
            Doc::Text("={"),
            group(indent(Doc::List(vec![
                Doc::Softline,
                group(contents),
                dedent(Doc::Softline),
            ]))),
            Doc::Text("}"),
        ])
    }

    fn quoted(&self, name: &'a str, value: &Value<'a>, regular: bool) -> Doc<'a> {
        let chunks = match value {
            Value::None => return Doc::Text(name),
            Value::Expression(code) => {
                return Doc::List(vec![Doc::Text(name), self.braced("={", code)]);
            }
            Value::Chunks(chunks) => chunks,
        };
        let quote = if chunks
            .iter()
            .any(|chunk| matches!(chunk, Chunk::Text(text) if text.contains('"')))
        {
            "'"
        } else {
            "\""
        };
        let holds_a_string = chunks
            .iter()
            .any(|chunk| matches!(chunk, Chunk::Text(text) if text.contains(['"', '\''])));
        let fills_lines = name.starts_with("style:") && !holds_a_string;
        let mut docs = vec![Doc::Text(name), Doc::Text("="), Doc::Text(quote)];
        let last = chunks.len().saturating_sub(1);
        for (index, chunk) in chunks.iter().enumerate() {
            match chunk {
                Chunk::Expression(code) => {
                    let js = Js {
                        single_quote: true,
                        ..Js::default()
                    };
                    docs.extend([Doc::Text("{"), self.js(code, js), Doc::Text("}")]);
                }
                Chunk::Text(text) if fills_lines => docs.push(if is_blank(text) {
                    whitespace(text)
                } else {
                    Doc::Fill(words(text))
                }),
                Chunk::Text(text) if name == "class" && regular => {
                    let text = self.text(&class_text(text, index == last));
                    docs.extend(block_breaks(text));
                }
                Chunk::Text(text) => docs.extend(block_breaks(text)),
            }
        }
        docs.push(Doc::Text(quote));
        Doc::List(docs)
    }
}

fn has_quoted_value(written: &str) -> bool {
    written
        .split_once('=')
        .is_some_and(|(_, value)| value.trim_start().starts_with(['"', '\'']))
}

fn class_text(text: &str, is_last: bool) -> String {
    let mut out = String::with_capacity(text.len());
    let mut run = 0;
    let mut after_word = false;
    let mut spaces = String::new();
    for c in text.chars() {
        if matches!(c, ' ' | '\t') {
            spaces.push(c);
            run += 1;
            continue;
        }
        if run > 0 {
            if !after_word {
                out.push_str(&spaces);
            } else if c != '\n' {
                out.push(' ');
            }
            spaces.clear();
            run = 0;
        }
        out.push(c);
        after_word = c != '\n';
    }
    if run > 0 {
        if !after_word {
            out.push_str(&spaces);
        } else if !is_last {
            out.push(' ');
        }
    }
    out
}

fn trim_children(nodes: &mut [Node<'_>]) {
    let first = nodes
        .iter()
        .position(|node| !node.is_blank_text())
        .unwrap_or(nodes.len().saturating_sub(1));
    let last = nodes
        .iter()
        .rposition(|node| !node.is_blank_text())
        .unwrap_or(0);
    for node in nodes.iter_mut().take(first + 1) {
        node.trim_start();
    }
    for node in nodes.iter_mut().skip(last) {
        node.trim_end();
    }
}

fn with_trail<'a>(doc: Doc<'a>, trail: Option<Doc<'a>>) -> Doc<'a> {
    match trail {
        Some(trail) => group(Doc::List(vec![doc, trail])),
        None => doc,
    }
}

fn region_end<'a>(nodes: &mut Vec<Node<'a>>, end: usize) -> Option<Doc<'a>> {
    let first = nodes.iter().position(|node| node.start >= end)?;
    let mut docs = Vec::new();
    for at in first..(first + 2).min(nodes.len()) {
        let node = nodes.get(at)?;
        match node.kind {
            Kind::Text(text) if is_blank(text) => {
                docs.push(whitespace(text.strip_prefix('\n').unwrap_or(text)));
            }
            Kind::Comment(data) if is_region_end(data) => {
                docs.push(comment(data));
                docs.push(Doc::Hardline);
                nodes.drain(first..=at);
                return Some(group(Doc::List(docs)));
            }
            _ => return None,
        }
    }
    None
}

fn is_region_end(data: &str) -> bool {
    let lower = data.to_ascii_lowercase();
    lower.match_indices('#').any(|(at, _)| {
        lower
            .get(at + 1..)
            .map(str::trim_start)
            .and_then(|rest| rest.strip_prefix("endregion"))
            .is_some_and(|rest| !rest.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_'))
    })
}

fn options_comment<'a>(nodes: &mut Vec<Node<'a>>, start: usize) -> Option<Doc<'a>> {
    let before = nodes.iter().position(|node| node.end == start)?;
    let mut at = before;
    if nodes.get(at)?.is_blank_text() {
        at = at.checked_sub(1)?;
    }
    let node = nodes.get(at)?;
    let Kind::Comment(data) = node.kind else {
        return None;
    };
    if is_ignore(node, "prettier-ignore-start") || is_ignore(node, "prettier-ignore-end") {
        return None;
    }
    nodes.drain(at..=before);
    Some(comment(data))
}

fn is_ignored(part: &Part<'_>) -> bool {
    part.comments
        .last()
        .is_some_and(|(data, _)| data.trim() == "prettier-ignore")
}

fn attach_comments(root: &mut Root<'_>) {
    for part in [&mut root.module, &mut root.instance, &mut root.css]
        .into_iter()
        .flatten()
    {
        let mut start = part.start;
        let mut pending: Option<(usize, bool)> = None;
        let mut comments = Vec::new();
        let mut attached: Option<(usize, usize)> = None;
        loop {
            let at = root.children.partition_point(|node| node.end < start);
            let Some(node) = root.children.get(at).filter(|node| node.end == start) else {
                break;
            };
            start = node.start;
            match node.kind {
                Kind::Comment(data)
                    if !is_ignore(node, "prettier-ignore-start")
                        && !is_ignore(node, "prettier-ignore-end") =>
                {
                    let blank = pending.is_some_and(|(_, blank)| blank);
                    let through = pending.map_or(at, |(text, _)| text);
                    comments.push((data, blank));
                    let last = attached.map_or(through, |(_, last)| last);
                    attached = Some((at, last));
                    pending = None;
                }
                Kind::Text(text) if is_blank(text) && !text.is_empty() => {
                    pending = Some((at, text.matches('\n').count() > 1));
                }
                _ => break,
            }
        }
        if let Some((first, last)) = attached {
            root.children.drain(first..=last);
        }
        comments.reverse();
        part.comments = comments;
    }
}

fn merge_text<'a>(allocator: &'a Allocator, nodes: &mut Vec<Node<'a>>) {
    let mut at = 0;
    while at + 1 < nodes.len() {
        let merged = match (nodes.get(at), nodes.get(at + 1)) {
            (
                Some(Node {
                    kind: Kind::Text(current),
                    ..
                }),
                Some(Node {
                    kind: Kind::Text(next),
                    end,
                    ..
                }),
            ) => {
                let runs_into_next = !next.is_empty() && !next.starts_with(is_space);
                let before = if runs_into_next {
                    current
                } else {
                    current.trim_end_matches(is_space)
                };
                let text = format!("{before}{next}");
                let text: &'a str = allocator.alloc_str(&text);
                Some((text, *end))
            }
            _ => None,
        };
        if let Some((text, end)) = merged {
            if let Some(node) = nodes.get_mut(at) {
                node.kind = Kind::Text(text);
                node.start = end;
                node.end = end;
            }
            nodes.remove(at + 1);
        } else {
            at += 1;
        }
    }
}
