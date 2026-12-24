use std::borrow::Cow;

const SOON: u64 = 10;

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

fn after_comment(rest: &str) -> &str {
    rest.match_indices("--")
        .filter_map(|(at, _)| rest.get(at + 2..))
        .find_map(|after| after.strip_prefix('>').or_else(|| after.strip_prefix("!>")))
        .unwrap_or_default()
}

fn from_closing<'a>(rest: &'a str, name: &str) -> &'a str {
    rest.match_indices("</")
        .filter_map(|(at, _)| rest.get(at..))
        .find(|tail| {
            tail.get(2..2 + name.len())
                .is_some_and(|found| found.eq_ignore_ascii_case(name))
        })
        .unwrap_or_default()
}

pub(crate) fn tags(source: &str, wanted: &dyn Fn(&str) -> bool) -> Vec<Tag> {
    scan(source, wanted, true)
}

fn scan(source: &str, wanted: &dyn Fn(&str) -> bool, without_scripts: bool) -> Vec<Tag> {
    let mut found = Vec::new();
    let mut line = 1;
    let mut rest = source;
    while let Some(at) = rest.find('<') {
        let (before, tail) = rest.split_at(at);
        line += before.matches('\n').count();
        let next = if tail.starts_with("<!--") {
            after_comment(tail)
        } else if let Some(mut tag) = tag(tail) {
            let after = tail.get(1 + tag_end(tail.get(1..).unwrap_or_default())..);
            let after = after.unwrap_or_default();
            let next = if matches!(tag.name.as_str(), "script" | "style")
                || (!without_scripts
                    && matches!(
                        tag.name.as_str(),
                        "noscript" | "template" | "textarea" | "title" | "iframe"
                    )) {
                from_closing(after, &tag.name)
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

pub(crate) fn decoded(bytes: &[u8]) -> String {
    let wide = |rest: &[u8], unit: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = rest
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| unit(*pair))
            .collect();
        String::from_utf16_lossy(&units)
    };
    match bytes {
        [0xff, 0xfe, rest @ ..] => wide(rest, u16::from_le_bytes),
        [0xfe, 0xff, rest @ ..] => wide(rest, u16::from_be_bytes),
        [0xef, 0xbb, 0xbf, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    }
}

fn refresh(content: &str) -> Option<&str> {
    let content = content.trim_start();
    let after = content.trim_start_matches(|c: char| c.is_ascii_digit());
    let seconds = content.get(..content.len() - after.len())?;
    let after = after.trim_start_matches(|c: char| c.is_ascii_digit() || c == '.');
    let soon = match seconds {
        "" => content.starts_with('.'),
        seconds => seconds.parse::<u64>().is_ok_and(|seconds| seconds <= SOON),
    };
    if !soon {
        return None;
    }
    let target = after.strip_prefix(|c: char| c.is_whitespace() || matches!(c, ';' | ','))?;
    let target = target.trim_start().trim_start_matches([';', ',']).trim();
    let target = target
        .get(..3)
        .filter(|start| start.eq_ignore_ascii_case("url"))
        .and_then(|_| target.get(3..)?.trim_start().strip_prefix('='))
        .map_or(target, str::trim_start);
    let quoted = ['"', '\'']
        .into_iter()
        .find_map(|quote| target.strip_prefix(quote)?.split(quote).next());
    Some(quoted.unwrap_or(target)).filter(|target| !target.is_empty())
}

fn refreshes(tag: &Tag) -> Option<&str> {
    let refreshing = tag.name == "meta"
        && tag
            .get("http-equiv")
            .is_some_and(|found| found.eq_ignore_ascii_case("refresh"));
    refreshing.then(|| refresh(tag.get("content")?)).flatten()
}

fn landing(tags: &[Tag], page: &url::Url) -> Option<url::Url> {
    let mut base = None;
    for tag in tags {
        if tag.name == "base" && base.is_none() {
            base = tag.get("href").and_then(|href| page.join(href).ok());
        }
        if let Some(target) = refreshes(tag) {
            let target = base.as_ref().unwrap_or(page).join(target).ok()?;
            return matches!(target.scheme(), "http" | "https").then_some(target);
        }
    }
    None
}

fn leaves(tags: &[Tag], path: &str) -> bool {
    let own = path.replace('%', "%25").replace('?', "%3F");
    let own = format!("http://folder.invalid/{}", own.replace('#', "%23"));
    let Ok(own) = url::Url::parse(&own) else {
        return false;
    };
    landing(tags, &own).is_some_and(|target| super::live::another_page(&own, &target))
}

pub(crate) fn redirect(source: &str, page: &url::Url) -> Option<url::Url> {
    let wanted = |name: &str| matches!(name, "meta" | "base");
    landing(&scan(source, &wanted, false), page)
}

fn starts_whole(source: &str) -> bool {
    let mut rest = source.trim_start();
    while let Some(comment) = rest.strip_prefix("<!--") {
        rest = after_comment(comment).trim_start();
    }
    is_html(rest.as_bytes())
}

pub(crate) fn kind(source: &str, path: &str) -> Kind {
    let whole = starts_whole(source);
    let wanted = |name: &str| {
        matches!(
            name,
            "html" | "head" | "body" | "meta" | "link" | "title" | "base"
        )
    };
    let head = scan(source, &wanted, false);
    if !whole
        && !head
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
    if leaves(&head, path) {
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
        let own = super::pages::key(&format!("/{path}"));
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
    use super::{Kind, decoded, kind, redirect, tag, tags};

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
            (
                page("<link rel=canonical href='https://a.test/'>"),
                Kind::Copy,
            ),
            (
                page("<meta http-equiv=refresh content='0;URL=new.html'>"),
                Kind::Redirect,
            ),
            (
                page("<noscript><meta http-equiv=refresh content='0;url=/plain/'></noscript>"),
                Kind::Page,
            ),
            (
                page("<meta http-equiv=refresh content='1800;url=/logged-out/'>"),
                Kind::Page,
            ),
            (
                page("<meta http-equiv=refresh content='5;url=/docs/a/'>"),
                Kind::Page,
            ),
            (
                page("<meta http-equiv=refresh content='0;url=/en/docs/a/'>"),
                Kind::Redirect,
            ),
            (
                page("<meta http-equiv=refresh content='5;url=#a'>"),
                Kind::Page,
            ),
            (
                page("<base href='/docs/a/'><meta http-equiv=refresh content='5;url=./'>"),
                Kind::Page,
            ),
            (
                page("<base href='/deep/'><meta http-equiv=refresh content='0;url=x'>"),
                Kind::Redirect,
            ),
            (
                page("<template><meta http-equiv=refresh content='0;url=/x/'></template>"),
                Kind::Page,
            ),
            (
                "<!-- made --><!doctype html><meta charset=utf-8><h1>x".to_owned(),
                Kind::Page,
            ),
            (
                page("<!-- for <noscript> users --><meta name=robots content=noindex>"),
                Kind::Unindexed,
            ),
            (
                page("<title>The <script> tag</title><meta name=robots content=noindex>"),
                Kind::Unindexed,
            ),
            (
                page("<SCRIPT>a</SCRIPT><meta name=robots content=noindex>"),
                Kind::Unindexed,
            ),
            (
                "<!doctype html>\n<meta charset=utf-8><h1>Home".to_owned(),
                Kind::Page,
            ),
            ("google-site-verification: x".to_owned(), Kind::Fragment),
            ("<div>part</div>".to_owned(), Kind::Fragment),
        ] {
            assert_eq!(kind(&source, "docs/a/index.html"), expected, "{source}");
        }
    }

    #[test]
    fn refresh_tags_are_read_as_browsers_read_them() {
        let page = |head: &str| format!("<html><head>{head}</head><body></body></html>");
        for (content, target) in [
            ("0;url=/New/", Some("https://a.test/New/")),
            ("4; URL = 'https://a.test/x'", Some("https://a.test/x")),
            ("0,/x", Some("https://a.test/x")),
            ("0;next.html", Some("https://a.test/docs/next.html")),
            ("0 url=next.html", Some("https://a.test/docs/next.html")),
            ("0 next.html", Some("https://a.test/docs/next.html")),
            ("url=/x", None),
            ("5;url=", None),
            ("99999999999999999999999;url=/x", None),
            ("0;url=mailto:a@a.test", None),
            ("300", None),
            ("1800;url=/logged-out/", None),
        ] {
            let source = page(&format!("<meta http-equiv=Refresh content=\"{content}\">"));
            let own = url::Url::parse("https://a.test/docs/").unwrap();
            let found = redirect(&source, &own).map(|url| url.to_string());
            assert_eq!(found.as_deref(), target, "{content}");
        }
        let wide: Vec<u8> = [0xff, 0xfe]
            .into_iter()
            .chain("<html>é".encode_utf16().flat_map(u16::to_le_bytes))
            .collect();
        assert_eq!(decoded(&wide), "<html>é");
        for canonical in [
            "https://a.test/",
            "https://a.test",
            "/",
            "https://a.test/index.html",
        ] {
            let home = page(&format!("<link rel=canonical href='{canonical}'>"));
            assert_eq!(kind(&home, "index.html"), Kind::Page, "{canonical}");
        }
    }
}
