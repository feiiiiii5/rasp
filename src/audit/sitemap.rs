use std::collections::{HashSet, VecDeque};
use std::io::Read as _;

use anyhow::{Context as _, Result, bail};
use quick_xml::events::Event;
use quick_xml::reader::Reader;
use url::Url;

#[derive(Debug, Clone, Copy)]
pub(crate) struct Limits {
    pub(crate) depth: usize,
    pub(crate) files: usize,
    pub(crate) bytes: u64,
    pub(crate) urls: usize,
}

pub(crate) const LIMITS: Limits = Limits {
    depth: 5,
    files: 1000,
    bytes: 50 * 1024 * 1024,
    urls: 100_000,
};
const MOST_NOTES: usize = 100;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Entry {
    pub(crate) url: Url,
    pub(crate) sitemap: String,
    pub(crate) line: usize,
}

#[derive(Debug, Default)]
pub(crate) struct Crawl {
    pub(crate) entries: Vec<Entry>,
    pub(crate) read: Vec<String>,
    pub(crate) notes: Vec<String>,
    pub(crate) incomplete: bool,
    more: usize,
}

impl Crawl {
    fn note(&mut self, text: String) {
        if self.notes.len() < MOST_NOTES {
            self.notes.push(text);
        } else {
            self.more += 1;
        }
    }

    fn finished(mut self) -> Self {
        if self.more > 0 {
            self.notes
                .push(format!("{} more messages about the sitemaps", self.more));
        }
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Location {
    text: String,
    line: usize,
}

#[derive(Debug, Default)]
struct Document {
    pages: Vec<Location>,
    children: Vec<Location>,
    broken: Option<String>,
}

pub(crate) fn robots_sitemaps(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|line| line.split('#').next()?.split_once(':'))
        .filter(|(key, _)| key.trim().eq_ignore_ascii_case("sitemap"))
        .map(|(_, value)| value.trim().to_owned())
        .filter(|value| !value.is_empty())
        .collect()
}

pub(crate) fn unpacked(bytes: Vec<u8>, limit: u64) -> Result<Vec<u8>> {
    if !bytes.starts_with(&[0x1f, 0x8b]) {
        return Ok(bytes);
    }
    let mut out = Vec::new();
    let read = flate2::read::MultiGzDecoder::new(bytes.as_slice())
        .take(limit.saturating_add(1))
        .read_to_end(&mut out)
        .context("the gzip data is broken")?;
    if u64::try_from(read).unwrap_or(u64::MAX) > limit {
        bail!("it unpacks to more than {} MB", limit.div_euclid(1 << 20));
    }
    Ok(out)
}

struct Lines<'a> {
    source: &'a [u8],
    at: usize,
    line: usize,
}

impl Lines<'_> {
    fn at(&mut self, position: usize) -> usize {
        if let Some(passed) = self.source.get(self.at..position) {
            self.line += memchr::memchr_iter(b'\n', passed).count();
            self.at = position;
        }
        self.line
    }
}

fn quoted(text: &str) -> String {
    let short: String = text
        .chars()
        .take(200)
        .map(|c| match c {
            '`' => '\'',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    format!("`{short}`")
}

fn parse_xml(source: &[u8], most: usize) -> Result<Document> {
    let mut reader = Reader::from_reader(source);
    reader.config_mut().trim_text(false);
    let mut document = Document::default();
    let mut stack: Vec<String> = Vec::new();
    let mut own_prefix: Option<String> = None;
    let mut text = String::new();
    let mut lines = Lines {
        source,
        at: 0,
        line: 1,
    };
    loop {
        let position = usize::try_from(reader.buffer_position()).unwrap_or(usize::MAX);
        match reader.read_event() {
            Ok(Event::Start(tag)) => {
                let name = tag.name();
                let prefix = name.prefix().map(|prefix| prefix.as_ref().to_owned());
                let name = name.local_name().as_ref().to_ascii_lowercase();
                if stack.is_empty() && name != "urlset" && name != "sitemapindex" {
                    bail!("it is <{name}> and not a sitemap");
                }
                if stack.is_empty() {
                    own_prefix.clone_from(&prefix);
                }
                stack.push(if prefix == own_prefix {
                    name
                } else {
                    format!("extension:{name}")
                });
                text.clear();
            }
            Ok(Event::Text(part)) => text.push_str(&part),
            Ok(Event::CData(part)) => text.push_str(&part),
            Ok(Event::GeneralRef(entity)) => {
                let raw = format!("&{};", &*entity);
                text.push_str(
                    &quick_xml::escape::unescape(&raw)
                        .map_or_else(|_| raw.clone(), std::borrow::Cow::into_owned),
                );
            }
            Ok(Event::End(_)) => {
                let closed = stack.pop();
                let parent = stack.last().map(String::as_str);
                if closed.as_deref() == Some("loc") && !text.trim().is_empty() {
                    let location = Location {
                        text: text.trim().to_owned(),
                        line: lines.at(position),
                    };
                    if document.pages.len() + document.children.len() > most {
                        if !document.children.is_empty() {
                            document.broken = Some(format!("more than {most} entries"));
                        }
                        return Ok(document);
                    }
                    match parent {
                        Some("url") => document.pages.push(location),
                        Some("sitemap") => document.children.push(location),
                        _ => {}
                    }
                }
                text.clear();
            }
            Ok(Event::Eof) => {
                if let Some(open) = stack.last() {
                    document.broken = Some(format!("it ends inside <{open}>"));
                } else if document.pages.is_empty()
                    && document.children.is_empty()
                    && lines.at(source.len()) == 1
                    && source.trim_ascii().is_empty()
                {
                    bail!("it is empty");
                }
                return Ok(document);
            }
            Ok(_) => {}
            Err(error) => {
                let line = lines.at(position.min(source.len()));
                document.broken = Some(format!("broken XML near line {line}: {error}"));
                return Ok(document);
            }
        }
    }
}

fn parse_text(source: &str) -> Result<Document> {
    let pages: Vec<Location> = source
        .lines()
        .enumerate()
        .map(|(index, line)| Location {
            text: line.trim().to_owned(),
            line: index + 1,
        })
        .filter(|location| !location.text.is_empty())
        .collect();
    if pages.is_empty() {
        bail!("it is empty");
    }
    if let Some(wrong) = pages
        .iter()
        .find(|page| !(page.text.starts_with("http://") || page.text.starts_with("https://")))
    {
        bail!(
            "it is neither XML nor a list of URLs: line {} is not a URL",
            wrong.line
        );
    }
    Ok(Document {
        pages,
        ..Document::default()
    })
}

fn parse(bytes: &[u8], most: usize) -> Result<Document> {
    let source = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    if source.trim_ascii_start().starts_with(b"<") {
        parse_xml(source, most)
    } else {
        parse_text(&String::from_utf8_lossy(source))
    }
}

type Fetch<'a> = &'a dyn Fn(&Url) -> Result<Vec<u8>>;

pub(crate) fn crawl(start: &[Url], limits: Limits, fetch: Fetch<'_>) -> Crawl {
    let mut found = Crawl::default();
    let mut seen: HashSet<Url> = HashSet::new();
    let mut queue: VecDeque<(Url, usize)> = VecDeque::new();
    for url in start {
        if seen.len() < limits.files && seen.insert(url.clone()) {
            queue.push_back((url.clone(), 0));
        }
    }
    let mut unread: usize = 0;
    while let Some((url, depth)) = queue.pop_front() {
        let document = fetch(&url)
            .and_then(|bytes| unpacked(bytes, limits.bytes))
            .and_then(|bytes| parse(&bytes, limits.urls));
        let document = match document {
            Ok(document) => document,
            Err(error) => {
                found.incomplete = true;
                found.note(format!("cannot use the sitemap {url}: {error:#}"));
                continue;
            }
        };
        found.read.push(url.to_string());
        if let Some(broken) = &document.broken {
            found.incomplete = true;
            found.note(format!(
                "the sitemap {url} has {broken}; used the {} before that",
                crate::style::plural(document.pages.len() + document.children.len(), "location")
            ));
        }
        for child in document.children {
            match url.join(&child.text) {
                Ok(_) if depth >= limits.depth => found.note(format!(
                    "sitemap {} is nested more than {} levels deep; left out",
                    quoted(&child.text),
                    limits.depth
                )),
                Ok(next) if seen.contains(&next) => found.note(format!(
                    "sitemap {next} is listed more than once, or by itself; read it once"
                )),
                Ok(_) if seen.len() >= limits.files => unread += 1,
                Ok(next) => {
                    _ = seen.insert(next.clone());
                    queue.push_back((next, depth + 1));
                }
                Err(error) => found.note(format!(
                    "{url} line {}: {} is not a URL: {error}",
                    child.line,
                    quoted(&child.text)
                )),
            }
        }
        for page in document.pages {
            if found.entries.len() >= limits.urls {
                found.note(format!(
                    "stopped after {} pages; the sitemaps list more",
                    crate::style::thousands(limits.urls)
                ));
                return found.finished();
            }
            match url.join(&page.text) {
                Ok(target) if matches!(target.scheme(), "http" | "https" | "file") => {
                    found.entries.push(Entry {
                        url: target,
                        sitemap: url.to_string(),
                        line: page.line,
                    });
                }
                _ => found.note(format!(
                    "{url} line {}: {} is not an http(s) URL",
                    page.line,
                    quoted(&page.text)
                )),
            }
        }
    }
    if unread > 0 {
        found.note(format!(
            "stopped after {} sitemaps; {unread} left unread",
            limits.files
        ));
    }
    found.finished()
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::io::Write as _;

    use anyhow::{Result, anyhow};
    use url::Url;

    use super::{Crawl, LIMITS, Limits, crawl, robots_sitemaps};

    fn run(files: &[(&str, &[u8])], limits: Limits) -> Crawl {
        let files: HashMap<String, Vec<u8>> = files
            .iter()
            .map(|(path, body)| (format!("https://a.test{path}"), body.to_vec()))
            .collect();
        let fetch = |url: &Url| -> Result<Vec<u8>> {
            files
                .get(url.as_str())
                .cloned()
                .ok_or_else(|| anyhow!("HTTP 404"))
        };
        crawl(
            &[Url::parse("https://a.test/sitemap.xml").unwrap()],
            limits,
            &fetch,
        )
    }

    fn paths(crawl: &Crawl) -> Vec<&str> {
        crawl.entries.iter().map(|entry| entry.url.path()).collect()
    }

    fn urlset(paths: &[&str]) -> String {
        let urls: Vec<String> = paths
            .iter()
            .map(|path| format!("  <url><loc>https://a.test{path}</loc></url>\n"))
            .collect();
        let urls = urls.concat();
        format!(
            "<?xml version=\"1.0\"?>\n<urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">\n{urls}</urlset>"
        )
    }

    #[test]
    fn robots_lines_are_read_whatever_their_case() {
        let text = "User-agent: *\nDisallow:\nSITEMAP:https://a.test/one.xml # main\nsitemap: https://a.test/two.xml\nSitemap:\n";
        assert_eq!(
            robots_sitemaps(text),
            ["https://a.test/one.xml", "https://a.test/two.xml"]
        );
    }

    #[test]
    fn an_index_leads_to_plain_gzipped_and_text_sitemaps() {
        let mut gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        gzip.write_all(urlset(&["/b/"]).as_bytes()).unwrap();
        let gzip = gzip.finish().unwrap();
        let index = "<sitemapindex><sitemap><loc>/one.xml</loc></sitemap><sitemap><loc>https://a.test/two.xml.gz</loc></sitemap><sitemap><loc>https://a.test/three.txt</loc></sitemap></sitemapindex>";
        let found = run(
            &[
                ("/sitemap.xml", index.as_bytes()),
                ("/one.xml", urlset(&["/a/"]).as_bytes()),
                ("/two.xml.gz", &gzip),
                ("/three.txt", b"https://a.test/c/\n\nhttps://a.test/d/\n"),
            ],
            LIMITS,
        );
        assert_eq!(paths(&found), ["/a/", "/b/", "/c/", "/d/"], "{found:#?}");
        assert!(found.notes.is_empty(), "{found:#?}");
        assert_eq!(found.entries[0].line, 3, "line of the entry");
        assert_eq!(found.entries[3].line, 3, "line of the text entry");
    }

    #[test]
    fn image_locations_entities_and_cdata_are_understood() {
        let xml = "<urlset xmlns:image=\"i\"><url><loc>\n https://a.test/?a=1&amp;b=2 \n</loc><image:image><image:loc>https://a.test/x.png</image:loc></image:image></url><url><loc><![CDATA[https://a.test/c]]></loc></url></urlset>";
        let found = run(&[("/sitemap.xml", xml.as_bytes())], LIMITS);
        let urls: Vec<&str> = found.entries.iter().map(|e| e.url.as_str()).collect();
        assert_eq!(urls, ["https://a.test/?a=1&b=2", "https://a.test/c"]);
        let prefixed = "<sm:urlset xmlns:sm=\"s\"><sm:url><sm:loc>https://a.test/p/</sm:loc></sm:url></sm:urlset>";
        assert_eq!(
            paths(&run(&[("/sitemap.xml", prefixed.as_bytes())], LIMITS)),
            ["/p/"]
        );
    }

    #[test]
    fn loops_end_with_a_note() {
        let index = "<sitemapindex><sitemap><loc>https://a.test/sitemap.xml</loc></sitemap><sitemap><loc>https://a.test/b.xml</loc></sitemap></sitemapindex>";
        let back =
            "<sitemapindex><sitemap><loc>https://a.test/sitemap.xml</loc></sitemap></sitemapindex>";
        let found = run(
            &[
                ("/sitemap.xml", index.as_bytes()),
                ("/b.xml", back.as_bytes()),
            ],
            LIMITS,
        );
        assert!(found.entries.is_empty(), "{found:#?}");
        assert_eq!(found.read.len(), 2, "{found:#?}");
        assert!(
            found.notes[0].contains("listed more than once"),
            "{found:#?}"
        );
    }

    #[test]
    fn broken_xml_keeps_what_came_before_and_says_so() {
        let cut =
            "<urlset><url><loc>https://a.test/a/</loc></url>\n<url><loc>https://a.test/b/</lo";
        let found = run(&[("/sitemap.xml", cut.as_bytes())], LIMITS);
        assert_eq!(paths(&found), ["/a/"], "{found:#?}");
        assert!(found.notes[0].contains("used the 1 location"), "{found:#?}");
        let wrong = "<urlset>\n<url><loc>https://a.test/a/</loc></url>\n<url><loc>x</url>";
        let found = run(&[("/sitemap.xml", wrong.as_bytes())], LIMITS);
        assert_eq!(paths(&found), ["/a/"], "{found:#?}");
        assert!(
            found.notes[0].contains("broken XML near line 3"),
            "{found:#?}"
        );
    }

    #[test]
    fn a_page_or_an_error_text_is_not_taken_for_a_sitemap() {
        for (body, expected) in [
            (
                "<!doctype html><html><body>app</body></html>",
                "<html> and not a sitemap",
            ),
            ("not found", "neither XML nor a list of URLs"),
            ("", "it is empty"),
            ("\u{1f}\u{8b}x", "neither XML"),
        ] {
            let found = run(&[("/sitemap.xml", body.as_bytes())], LIMITS);
            assert!(found.read.is_empty(), "{body}: {found:#?}");
            assert!(found.notes[0].contains(expected), "{body}: {found:#?}");
        }
        let found = run(&[("/sitemap.xml", &[0x1f, 0x8b, 1, 2])], LIMITS);
        assert!(found.notes[0].contains("gzip data is broken"), "{found:#?}");
    }

    #[test]
    fn depth_count_and_size_are_limited() {
        let small = Limits {
            depth: 1,
            files: 3,
            bytes: 2000,
            urls: 2,
        };
        let deep = "<sitemapindex><sitemap><loc>/b.xml</loc></sitemap></sitemapindex>";
        let deeper = "<sitemapindex><sitemap><loc>/c.xml</loc></sitemap></sitemapindex>";
        let found = run(
            &[
                ("/sitemap.xml", deep.as_bytes()),
                ("/b.xml", deeper.as_bytes()),
            ],
            small,
        );
        assert!(
            found.notes[0].contains("more than 1 levels deep"),
            "{found:#?}"
        );
        let found = run(
            &[("/sitemap.xml", urlset(&["/a", "/b", "/c"]).as_bytes())],
            small,
        );
        assert_eq!(found.entries.len(), 2, "{found:#?}");
        assert!(
            found.notes[0].contains("stopped after 2 pages"),
            "{found:#?}"
        );
        let many: Vec<String> = (0..9)
            .map(|n| format!("<sitemap><loc>/{n}.xml</loc></sitemap>"))
            .collect();
        let many = many.concat();
        let index = format!("<sitemapindex>{many}</sitemapindex>");
        let empty = urlset(&[]);
        let files: Vec<(String, &[u8])> = (0..9)
            .map(|n| (format!("/{n}.xml"), empty.as_bytes()))
            .collect();
        let mut all: Vec<(&str, &[u8])> = files.iter().map(|(p, b)| (p.as_str(), *b)).collect();
        all.push(("/sitemap.xml", index.as_bytes()));
        let found = run(&all, Limits { urls: 20, ..small });
        assert_eq!(found.read.len(), 3, "{found:#?}");
        assert!(
            found.notes[0].contains("stopped after 3 sitemaps; 7 left"),
            "{found:#?}"
        );
        let mut bomb = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        bomb.write_all(&vec![b' '; 100_000]).unwrap();
        let bomb = bomb.finish().unwrap();
        let found = run(&[("/sitemap.xml", &bomb)], small);
        assert!(
            found.notes[0].contains("unpacks to more than"),
            "{found:#?}"
        );
    }

    #[test]
    fn a_hostile_index_costs_a_bounded_number_of_requests_and_notes() {
        let children: Vec<String> = (0..5000)
            .map(|n| format!("<sitemap><loc>https://a.test/{n}.xml</loc></sitemap>"))
            .collect();
        let index = format!("<sitemapindex>{}</sitemapindex>", children.concat());
        let asked = std::cell::Cell::new(0);
        let fetch = |url: &Url| -> Result<Vec<u8>> {
            asked.set(asked.get() + 1);
            if url.path() == "/sitemap.xml" {
                Ok(index.clone().into_bytes())
            } else {
                Err(anyhow!("HTTP 404"))
            }
        };
        let start = [Url::parse("https://a.test/sitemap.xml").unwrap()];
        let found = crawl(&start, LIMITS, &fetch);
        assert_eq!(asked.get(), LIMITS.files, "failures count too");
        assert_eq!(found.notes.len(), 101);
        assert_eq!(found.notes[100], "900 more messages about the sitemaps");
        let few = Limits { urls: 10, ..LIMITS };
        let found = run(&[("/sitemap.xml", index.as_bytes())], few);
        assert_eq!(found.notes.len(), 12, "reading stops: {:?}", found.notes);
        assert!(
            found.notes[0].contains("has more than 10 entries; used the 11"),
            "{:?}",
            found.notes
        );
    }

    #[test]
    fn text_of_a_sitemap_stays_on_one_line_inside_its_quotes() {
        let xml =
            "<urlset><url><loc>ftp://x\n::error::`![t](https://evil.test)</loc></url></urlset>";
        let found = run(&[("/sitemap.xml", xml.as_bytes())], LIMITS);
        assert!(
            found.notes[0].contains("`ftp://x ::error::'![t](https://evil.test)`"),
            "{:?}",
            found.notes
        );
    }
}
