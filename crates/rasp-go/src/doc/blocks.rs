use super::inline;
use super::lines::{ListMarker, list_marker, unindent};
use super::link_definitions::{LinkDefinition, LinkDefinitions};
use super::spans::{self, Kind};

pub(super) struct ListItem<'a> {
    number: &'a str,
    paragraphs: Vec<String>,
}

pub(super) struct List<'a> {
    items: Vec<ListItem<'a>>,
    blank_before: bool,
    blank_between: bool,
}

pub(super) enum Block<'a> {
    Code(Vec<&'a str>),
    Heading(&'a str),
    List(List<'a>),
    Paragraph(String),
}

pub(super) fn parse<'a>(lines: &[&'a str]) -> (Vec<Block<'a>>, LinkDefinitions<'a>) {
    let mut blocks = Vec::new();
    let mut links = LinkDefinitions::default();
    let mut previous_end = 0;
    for span in spans::parse(lines) {
        let body = &lines[span.start..span.end];
        match span.kind {
            Kind::Code => blocks.push(Block::Code(unindent(body))),
            Kind::Heading => blocks.push(Block::Heading(body[0][1..].trim())),
            Kind::OldHeading => blocks.push(Block::Heading(body[0].trim())),
            Kind::List => {
                blocks.push(Block::List(parse_list(
                    body,
                    previous_end < span.start,
                    &mut links,
                )));
            }
            Kind::Paragraph => {
                blocks.extend(parse_paragraph(body, &mut links).map(Block::Paragraph))
            }
        }
        previous_end = span.end;
    }
    (blocks, links)
}

fn parse_paragraph<'a>(lines: &[&'a str], links: &mut LinkDefinitions<'a>) -> Option<String> {
    let definitions: Option<Vec<_>> = lines
        .iter()
        .map(|line| LinkDefinition::parse(line))
        .collect();
    let Some(definitions) = definitions else {
        return Some(lines.join("\n"));
    };
    for definition in definitions {
        links.add(definition);
    }
    None
}

fn parse_list<'a>(
    lines: &[&'a str],
    blank_before: bool,
    links: &mut LinkDefinitions<'a>,
) -> List<'a> {
    let mut list = List {
        items: Vec::new(),
        blank_before,
        blank_between: false,
    };
    let numbered = list_marker(lines[0]).is_some_and(|marker| !marker.number.is_empty());
    let mut paragraph: Vec<&str> = Vec::new();
    for &line in lines {
        let marker = list_marker(line).filter(|marker| marker.number.is_empty() != numbered);
        if let Some(ListMarker { number, .. }) = marker {
            list.finish_paragraph(&mut paragraph, links);
            list.items.push(ListItem {
                number,
                paragraphs: Vec::new(),
            });
        }
        let content = marker.map_or(line, |marker| marker.rest).trim();
        if content.is_empty() {
            list.blank_between = true;
            list.finish_paragraph(&mut paragraph, links);
        } else {
            paragraph.push(content);
        }
    }
    list.finish_paragraph(&mut paragraph, links);
    list
}

impl<'a> List<'a> {
    fn finish_paragraph(&mut self, lines: &mut Vec<&'a str>, links: &mut LinkDefinitions<'a>) {
        if let Some(item) = self.items.last_mut() {
            item.paragraphs.extend(parse_paragraph(lines, links));
        }
        lines.clear();
    }

    fn needs_blank_between(&self) -> bool {
        self.blank_between || self.items.iter().any(|item| item.paragraphs.len() != 1)
    }

    fn print(&self, out: &mut String, links: &mut LinkDefinitions<'_>) {
        let blank_between = self.needs_blank_between();
        for (index, item) in self.items.iter().enumerate() {
            if index > 0 && blank_between {
                out.push('\n');
            }
            item.print(out, links);
        }
    }
}

impl ListItem<'_> {
    fn print(&self, out: &mut String, links: &mut LinkDefinitions<'_>) {
        out.push(' ');
        if self.number.is_empty() {
            out.push_str(" - ");
        } else {
            out.push_str(self.number);
            out.push_str(". ");
        }
        for (index, paragraph) in self.paragraphs.iter().enumerate() {
            if index > 0 {
                out.push_str("\n    ");
            }
            for (line_index, line) in inline::render(paragraph, links).split('\n').enumerate() {
                if line_index > 0 {
                    out.push_str("\n    ");
                }
                out.push_str(line);
            }
            out.push('\n');
        }
    }
}

impl Block<'_> {
    pub(super) fn needs_blank_before(&self) -> bool {
        match self {
            Self::List(list) => list.blank_before || list.needs_blank_between(),
            Self::Code(_) | Self::Heading(_) | Self::Paragraph(_) => true,
        }
    }

    pub(super) fn print(&self, out: &mut String, links: &mut LinkDefinitions<'_>) {
        match self {
            Self::Code(lines) => print_code(out, lines),
            Self::Heading(text) => {
                out.push_str("# ");
                out.push_str(text);
                out.push('\n');
            }
            Self::List(list) => list.print(out, links),
            Self::Paragraph(text) => {
                out.push_str(&inline::render(text, links));
                out.push('\n');
            }
        }
    }
}

fn print_code(out: &mut String, lines: &[&str]) {
    for line in lines {
        if !line.is_empty() {
            out.push('\t');
            out.push_str(line);
        }
        out.push('\n');
    }
}
