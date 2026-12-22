use std::borrow::Cow;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Tag {
    pub(crate) name: String,
    pub(crate) line: usize,
    pub(crate) attributes: Vec<(String, String)>,
}

impl Tag {
    pub(crate) fn get(&self, name: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }
}

fn unescaped(text: &str) -> String {
    let text = text.replace("&nbsp;", "\u{a0}");
    quick_xml::escape::unescape(&text).map_or_else(|_| text.clone(), Cow::into_owned)
}

fn tag_end(rest: &str) -> usize {
    let mut quote = None;
    for (index, byte) in rest.bytes().enumerate() {
        match (quote, byte) {
            (None, b'>') => return index,
            (None, b'"' | b'\'') => quote = Some(byte),
            (Some(open), _) if open == byte => quote = None,
            _ => {}
        }
    }
    rest.len()
}

fn attributes(mut text: &str) -> Vec<(String, String)> {
    let mut found = Vec::new();
    loop {
        text = text.trim_start_matches(|c: char| c.is_whitespace() || c == '/');
        let name_end = text
            .find(|c: char| c.is_whitespace() || c == '=')
            .unwrap_or(text.len());
        let (name, rest) = text.split_at(name_end);
        if name.is_empty() && rest.is_empty() {
            return found;
        }
        let after = rest.trim_start();
        let Some(value) = after.strip_prefix('=') else {
            found.push((name.to_ascii_lowercase(), String::new()));
            text = after;
            continue;
        };
        let value = value.trim_start();
        let quoted = ['"', '\''].into_iter().find_map(|quote| {
            let inner = value.strip_prefix(quote)?;
            Some(inner.split_once(quote).unwrap_or((inner, "")))
        });
        let (value, rest) = quoted.unwrap_or_else(|| {
            value.split_at(value.find(char::is_whitespace).unwrap_or(value.len()))
        });
        if !name.is_empty() {
            found.push((name.to_ascii_lowercase(), unescaped(value)));
        }
        text = rest;
    }
}

pub(crate) fn tag(text: &str) -> Option<Tag> {
    let inner = text.strip_prefix('<')?;
    let length = inner
        .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '-' | ':')))
        .unwrap_or(inner.len());
    let (name, rest) = inner.split_at(length);
    if !name.starts_with(|c: char| c.is_ascii_alphabetic()) {
        return None;
    }
    let (body, _) = rest.split_at(tag_end(rest));
    Some(Tag {
        name: name.to_ascii_lowercase(),
        line: 1,
        attributes: attributes(body),
    })
}

fn skipped<'a>(rest: &'a str, end: &str) -> &'a str {
    rest.find(end)
        .and_then(|at| rest.get(at + end.len()..))
        .unwrap_or_default()
}

pub(crate) fn tags(source: &str, wanted: &dyn Fn(&str) -> bool) -> Vec<Tag> {
    let mut found = Vec::new();
    let mut line = 1;
    let mut rest = source;
    while let Some(at) = rest.find('<') {
        let (before, tail) = rest.split_at(at);
        line += before.matches('\n').count();
        let next = if tail.starts_with("<!--") {
            skipped(tail, "-->")
        } else if let Some(mut tag) = tag(tail) {
            let after = tail.get(1 + tag_end(tail.get(1..).unwrap_or_default())..);
            let after = after.unwrap_or_default();
            let next = if tag.name == "script" || tag.name == "style" {
                let close = format!("</{}", tag.name);
                skipped(after, &close)
            } else {
                after
            };
            tag.line = line;
            if wanted(&tag.name) {
                found.push(tag);
            }
            next
        } else {
            tail.get(1..).unwrap_or_default()
        };
        let passed = tail.len() - next.len();
        line += tail
            .get(..passed)
            .map_or(0, |passed| passed.matches('\n').count());
        rest = next;
    }
    found
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Page,
    Unindexed,
    Copy,
    Redirect,
    Fragment,
}

pub(crate) fn kind(source: &str, path: &str) -> Kind {
    let head = tags(source, &|name| {
        matches!(name, "html" | "head" | "body" | "meta" | "link" | "title")
    });
    if !head
        .iter()
        .any(|tag| matches!(tag.name.as_str(), "html" | "head" | "body" | "title"))
    {
        return Kind::Fragment;
    }
    let meta = |key: &str, value: &str| {
        head.iter()
            .filter(|tag| tag.name == "meta")
            .find(|tag| {
                tag.get(key)
                    .is_some_and(|found| found.eq_ignore_ascii_case(value))
            })
            .and_then(|tag| tag.get("content"))
            .map(str::to_ascii_lowercase)
    };
    let redirects = meta("http-equiv", "refresh").is_some_and(|content| {
        content
            .split_once(['=', ';', ','])
            .is_some_and(|(_, target)| target.contains("url") || target.contains('/'))
    });
    if redirects {
        return Kind::Redirect;
    }
    if meta("name", "robots").is_some_and(|content| content.contains("noindex")) {
        return Kind::Unindexed;
    }
    let canonical = head
        .iter()
        .find(|tag| {
            tag.name == "link"
                && tag
                    .get("rel")
                    .is_some_and(|rel| rel.eq_ignore_ascii_case("canonical"))
        })
        .and_then(|tag| tag.get("href"));
    let elsewhere = canonical.is_some_and(|href| {
        let target =
            url::Url::parse(href).map_or_else(|_| href.to_owned(), |u| u.path().to_owned());
        let own = super::pages::key(path);
        let canonical = super::pages::key(&target);
        let own = own.trim_end_matches(".html").trim_end_matches('/');
        let canonical = canonical.trim_end_matches(".html").trim_end_matches('/');
        href.starts_with(['/', 'h']) && !canonical.ends_with(own)
    });
    if elsewhere { Kind::Copy } else { Kind::Page }
}

pub(crate) fn is_html(bytes: &[u8]) -> bool {
    bytes
        .trim_ascii_start()
        .get(..14)
        .is_some_and(|start| start.eq_ignore_ascii_case(b"<!doctype html"))
}

#[cfg(test)]
mod tests {
    use super::{Kind, kind, tag, tags};

    #[test]
    fn tags_keep_lines_attributes_and_skip_scripts_and_comments() {
        let source = "<!doctype html>\n<!-- <img>\n -->\n<script>\nlet a = '<img>';</script><img src=a.png alt=\"x > y\"\n  data-x='1 &amp; 2' hidden>\n<img/>";
        let found = tags(source, &|name| name == "img");
        assert_eq!(found.len(), 2, "{found:#?}");
        assert_eq!(found[0].line, 5);
        assert_eq!(found[0].get("src"), Some("a.png"));
        assert_eq!(found[0].get("alt"), Some("x > y"));
        assert_eq!(found[0].get("data-x"), Some("1 & 2"));
        assert_eq!(found[0].get("hidden"), Some(""));
        assert_eq!(found[1].line, 7);
        assert_eq!(tag("text"), None);
        assert_eq!(tag("</p>"), None);
        for odd in ["<a =", "<a b=\"", "<é>", "<", "<a / / x", "<a b='c'd>"] {
            drop(tags(odd, &|_| true));
        }
    }

    #[test]
    fn pages_say_what_they_are() {
        let page = |head: &str| format!("<html><head>{head}</head><body></body></html>");
        for (source, expected) in [
            (page("<title>x</title>"), Kind::Page),
            (
                page("<meta name=Robots content='NOINDEX, follow'>"),
                Kind::Unindexed,
            ),
            (
                page("<meta http-equiv=refresh content='0;url=/new/'>"),
                Kind::Redirect,
            ),
            (page("<meta http-equiv=refresh content='300'>"), Kind::Page),
            (
                page("<link rel=canonical href='https://a.test/docs/a/'>"),
                Kind::Page,
            ),
            (
                page("<link rel=canonical href='https://a.test/base/docs/a'>"),
                Kind::Page,
            ),
            (
                page("<link rel=canonical href='https://a.test/docs/b/'>"),
                Kind::Copy,
            ),
            ("google-site-verification: x".to_owned(), Kind::Fragment),
            ("<div>part</div>".to_owned(), Kind::Fragment),
        ] {
            assert_eq!(kind(&source, "/docs/a/index.html"), expected, "{source}");
        }
    }
}
