use std::ops::Range;

const RAW_TEXT: &[&str] = &["script", "style", "textarea", "title"];
const JSX_TYPES: &[&str] = &["babel", "jsx", "tsx", "typescript"];

pub(super) fn format_html<E>(
    text: &str,
    format: impl Fn(&str) -> Result<String, E>,
) -> Result<String, E> {
    if !has_html_tags(text) {
        return format(text);
    }
    let Some(hidden) = Marks::unused_in(text).and_then(|marks| Html::new(text, marks).hide())
    else {
        return Ok(text.to_owned());
    };
    let formatted = hidden.format(text, format)?;
    Ok(hidden
        .restore(&formatted)
        .unwrap_or_else(|| text.to_owned()))
}

fn has_html_tags(text: &str) -> bool {
    text.match_indices('{')
        .any(|(at, _)| tag_end(text, at, true).is_some())
}

pub(super) fn breaks_html<E>(text: &str, format: impl Fn(&str) -> Result<String, E>) -> bool {
    has_html_tags(text)
        && format(text).is_ok_and(|plain| {
            format_html(text, format)
                .ok()
                .is_none_or(|kept| kept != plain)
        })
}

fn tag_end(text: &str, start: usize, braces: bool) -> Option<usize> {
    let rest = text.get(start..)?;
    let close = if rest.starts_with("{%") {
        "%}"
    } else if rest.starts_with("{#") {
        "#}"
    } else if braces && rest.starts_with("{{{") {
        "}}}"
    } else if braces && rest.starts_with("{{") {
        "}}"
    } else {
        return None;
    };
    let inside = rest.get(close.len()..)?;
    Some(start + close.len() + inside.find(close)? + close.len())
}

#[derive(Debug, Clone, Copy)]
struct Marks {
    open: char,
    close: char,
    fill: char,
}

impl Marks {
    fn unused_in(text: &str) -> Option<Self> {
        let mut unused = ('\u{E000}'..='\u{F8FF}').filter(|private| !text.contains(*private));
        Some(Self {
            open: unused.next()?,
            close: unused.next()?,
            fill: unused.next()?,
        })
    }

    fn placeholder(self, tag: &str, fill: char) -> String {
        let width = tag.lines().next().unwrap_or(tag).chars().count();
        std::iter::once(self.open)
            .chain(std::iter::repeat_n(fill, width.saturating_sub(2)))
            .chain(std::iter::once(self.close))
            .collect()
    }
}

struct Hidden<'a> {
    marks: Marks,
    text: String,
    tags: Vec<(&'a str, String)>,
}

impl<'a> Hidden<'a> {
    fn new(text: &str, marks: Marks) -> Self {
        Self {
            marks,
            text: String::with_capacity(text.len()),
            tags: Vec::new(),
        }
    }

    fn push_tag(&mut self, tag: &'a str, fill: char) {
        let placeholder = self.marks.placeholder(tag, fill);
        self.text.push_str(&placeholder);
        self.tags.push((tag, placeholder));
    }

    fn format<E>(
        &self,
        source: &str,
        format: impl Fn(&str) -> Result<String, E>,
    ) -> Result<String, E> {
        format(&self.text).map_err(|error| format(source).err().unwrap_or(error))
    }

    fn restore(&self, formatted: &str) -> Option<String> {
        let mut out = String::with_capacity(formatted.len());
        let mut rest = formatted;
        for (tag, placeholder) in &self.tags {
            let at = rest.find(self.marks.open)?;
            out.push_str(rest.get(..at)?);
            out.push_str(tag);
            rest = rest.get(at..)?.strip_prefix(placeholder.as_str())?;
        }
        out.push_str(rest);
        let marks = [self.marks.open, self.marks.close, self.marks.fill];
        (!out.contains(marks)).then_some(out)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Text,
    Comment,
    Name,
    Attributes { value_next: bool },
    Quoted { single: bool },
    Unquoted,
    Raw,
}

struct Html<'a> {
    source: &'a str,
    hidden: Hidden<'a>,
    state: State,
    element: Range<usize>,
    attribute: Range<usize>,
    opening: Range<usize>,
    script_quote: Option<char>,
    raw_end: usize,
}

impl<'a> Html<'a> {
    fn new(source: &'a str, marks: Marks) -> Self {
        Self {
            source,
            hidden: Hidden::new(source, marks),
            state: State::Text,
            element: 0..0,
            attribute: 0..0,
            opening: 0..0,
            script_quote: None,
            raw_end: source.len(),
        }
    }

    fn hide(mut self) -> Option<Hidden<'a>> {
        let mut at = 0;
        while let Some(next) = self.source.get(at..)?.chars().next() {
            let braces = self.state != State::Raw || !self.in_jsx();
            if let Some(end) = tag_end(self.source.get(..self.raw_end)?, at, braces) {
                self.tag(at..end)?;
                at = end;
                continue;
            }
            let quoted = matches!(self.state, State::Quoted { .. });
            self.step(at, next);
            self.hidden.text.push(next);
            at += next.len_utf8();
            if !quoted && let Some(value) = self.templated_style(at) {
                at = value.end;
                let fill = if self.state == (State::Quoted { single: true }) {
                    '"'
                } else {
                    '}'
                };
                self.hidden.push_tag(self.source.get(value)?, fill);
            }
        }
        Some(self.hidden)
    }

    fn tag(&mut self, range: Range<usize>) -> Option<()> {
        let tag = self.source.get(range.clone())?;
        let plain = self.hidden.marks.fill;
        let fill = match self.state {
            State::Unquoted | State::Attributes { value_next: true } => return None,
            State::Name => {
                let spaced = self
                    .source
                    .get(range.end..)?
                    .starts_with(|next: char| next.is_whitespace());
                if tag.starts_with("{{") || !spaced {
                    return None;
                }
                self.hidden.text.push(' ');
                self.state = State::Attributes { value_next: false };
                plain
            }
            State::Quoted { single: true } => '"',
            State::Raw if self.name_is(&self.element, "style") => {
                self.script_quote.map_or('}', opposite)
            }
            State::Raw => self.script_quote.map_or(plain, opposite),
            State::Text | State::Comment | State::Attributes { .. } | State::Quoted { .. } => plain,
        };
        self.hidden.push_tag(tag, fill);
        Some(())
    }

    fn templated_style(&self, start: usize) -> Option<Range<usize>> {
        let State::Quoted { single } = self.state else {
            return None;
        };
        if !self.name_is(&self.attribute, "style") {
            return None;
        }
        let quote = if single { '\'' } else { '"' };
        let mut at = start;
        let mut templated = false;
        while let Some(next) = self.source.get(at..)?.chars().next() {
            if let Some(end) = tag_end(self.source, at, true) {
                templated = true;
                at = end;
            } else if next == quote {
                break;
            } else {
                at += next.len_utf8();
            }
        }
        templated.then_some(start..at)
    }

    fn step(&mut self, at: usize, next: char) {
        let rest = self.source.get(at..).unwrap_or_default();
        self.state = match self.state {
            State::Text if rest.starts_with("<!--") => State::Comment,
            State::Text if opens_tag(rest) => {
                self.opening = at..at;
                self.element = at + 1..at + 1;
                State::Name
            }
            State::Comment if rest.starts_with("-->") => State::Text,
            State::Name | State::Attributes { .. } | State::Unquoted if next == '>' => {
                self.leave_tag(at)
            }
            State::Name | State::Unquoted if next.is_whitespace() => {
                State::Attributes { value_next: false }
            }
            State::Name => {
                self.element.end = at + next.len_utf8();
                State::Name
            }
            State::Attributes { .. } if next == '=' => State::Attributes { value_next: true },
            State::Attributes { value_next } if next.is_whitespace() => {
                State::Attributes { value_next }
            }
            State::Attributes { value_next: true } if matches!(next, '"' | '\'') => State::Quoted {
                single: next == '\'',
            },
            State::Attributes { value_next: true } => State::Unquoted,
            State::Attributes { value_next: false } => {
                if self.attribute.end != at {
                    self.attribute.start = at;
                }
                self.attribute.end = at + next.len_utf8();
                State::Attributes { value_next: false }
            }
            State::Quoted { single } if next == if single { '\'' } else { '"' } => {
                State::Attributes { value_next: false }
            }
            State::Raw if self.closes_raw(rest) => {
                self.element = at + 1..at + 1;
                State::Name
            }
            State::Raw => {
                self.script_quote = quote_after(self.script_quote, next, self.escaped(at));
                State::Raw
            }
            state => state,
        };
    }

    fn leave_tag(&mut self, at: usize) -> State {
        self.opening.end = at;
        self.script_quote = None;
        self.raw_end = self.source.len();
        if RAW_TEXT.iter().any(|raw| self.name_is(&self.element, raw)) {
            let raw = self.source.get(at..).unwrap_or_default();
            if let Some((close, _)) = raw
                .match_indices("</")
                .find(|(close, _)| self.closes_raw(raw.get(*close..).unwrap_or_default()))
            {
                self.raw_end = at + close;
            }
            State::Raw
        } else {
            State::Text
        }
    }

    fn name_is(&self, range: &Range<usize>, name: &str) -> bool {
        self.source
            .get(range.clone())
            .is_some_and(|found| found.eq_ignore_ascii_case(name))
    }

    fn closes_raw(&self, rest: &str) -> bool {
        let Some(name) = self.source.get(self.element.clone()) else {
            return false;
        };
        rest.strip_prefix("</")
            .and_then(|closing| closing.get(..name.len()))
            .is_some_and(|closing| closing.eq_ignore_ascii_case(name))
    }

    fn in_jsx(&self) -> bool {
        self.name_is(&self.element, "script")
            && self
                .source
                .get(self.opening.clone())
                .is_some_and(|tag| JSX_TYPES.iter().any(|kind| tag.contains(kind)))
    }

    fn escaped(&self, at: usize) -> bool {
        let before = self.source.as_bytes().get(..at).unwrap_or_default();
        before
            .iter()
            .rev()
            .take_while(|byte| **byte == b'\\')
            .count()
            % 2
            == 1
    }
}

fn opens_tag(rest: &str) -> bool {
    let name = rest.strip_prefix('<').unwrap_or_default();
    rest.starts_with('<')
        && name
            .strip_prefix('/')
            .unwrap_or(name)
            .starts_with(|first: char| first.is_ascii_alphabetic())
}

const fn opposite(quote: char) -> char {
    match quote {
        '\'' => '"',
        _ => '\'',
    }
}

const fn quote_after(open: Option<char>, next: char, escaped: bool) -> Option<char> {
    match (open, next) {
        (Some('`'), '`') if !escaped => None,
        (Some('`'), _) => open,
        (_, '\n') => None,
        (Some(quote), _) if quote == next && !escaped => None,
        (None, '"' | '\'' | '`') => Some(next),
        _ => open,
    }
}
