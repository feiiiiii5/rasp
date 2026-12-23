use super::chars::is_letter;
use super::doc_link::is_doc_link;
use super::link_definitions::LinkDefinitions;
use super::url::UrlScanner;

pub(super) fn render(text: &str, links: &mut LinkDefinitions<'_>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut written = 0;
    let mut open = None;
    let mut label = String::new();
    for (index, c) in text.char_indices() {
        match c {
            '[' => open = Some(index),
            ']' => {
                if let Some(start) = open.take() {
                    let (before, inside) = (&text[..start], &text[start + 1..index]);
                    let after = &text[index + 1..];
                    if links.mark_used(&label) || is_doc_link(inside, before, after) {
                        render_text(&mut out, &text[written..start], true);
                        out.push('[');
                        render_text(&mut out, inside, false);
                        out.push(']');
                        written = index + 1;
                    }
                }
                label.clear();
            }
            '\n' | '\t' if open.is_some() => label.push(' '),
            _ if open.is_some() => label.push(c),
            _ => {}
        }
    }
    render_text(&mut out, &text[written..], true);
    out
}

fn render_text(out: &mut String, text: &str, detect_urls: bool) {
    let bytes = text.as_bytes();
    let mut urls = UrlScanner::new(bytes);
    let mut written = 0;
    let mut next = 0;
    while next < bytes.len() {
        if detect_urls && let Some(end) = urls.url_end(next).or_else(|| identifier_end(text, next))
        {
            next = end;
            continue;
        }
        let rest = &bytes[next..];
        if rest.starts_with(b"```") {
            next += 3;
            while rest.get(next) == Some(&b'`') {
                next += 1;
            }
            continue;
        }
        let quote = match rest {
            [b'`', b'`', ..] => '\u{201c}',
            [b'\'', b'\'', ..] => '\u{201d}',
            _ => {
                next += 1;
                continue;
            }
        };
        out.push_str(&text[written..next]);
        out.push(quote);
        next += 2;
        written = next;
    }
    out.push_str(&text[written..]);
}

pub(super) fn identifier_end(text: &str, start: usize) -> Option<usize> {
    let rest = text.get(start..)?;
    if rest.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let length = rest
        .find(|c: char| !(c == '_' || c.is_ascii_digit() || is_letter(c)))
        .unwrap_or(rest.len());
    (length > 0).then_some(start + length)
}
