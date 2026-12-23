use std::collections::{BTreeMap, BTreeSet, HashSet, VecDeque};
use std::io::Read as _;
use std::rc::Rc;
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, bail};
use quick_xml::events::{BytesStart, Event};
use quick_xml::reader::Reader;
use url::Url;

use super::run::progress;

#[derive(Debug, Clone, Copy)]
pub(crate) struct Limits {
    pub(crate) depth: usize,
    pub(crate) files: usize,
    pub(crate) bytes: u64,
    pub(crate) urls: usize,
    pub(crate) time: Duration,
    pub(crate) addresses: usize,
}

pub(crate) const LIMITS: Limits = Limits {
    depth: 5,
    files: 1000,
    bytes: 50 * 1024 * 1024,
    urls: 100_000,
    time: Duration::from_mins(5),
    addresses: 64 << 20,
};
const MOST_NOTES: usize = 100;
const MOST_NESTED: usize = 64;
const LONGEST_NAME: usize = 40;
const MOST_NAMESPACES: usize = 100;
const LONGEST_NAMESPACE: usize = 1000;
pub(crate) const LONGEST_ADDRESS: usize = 8192;
const TELL_EVERY: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Entry {
    pub(crate) url: Url,
    pub(crate) sitemap: Rc<str>,
    pub(crate) line: usize,
}

#[derive(Debug, Default)]
pub(crate) struct Crawl {
    pub(crate) entries: Vec<Entry>,
    pub(crate) parents: BTreeMap<Url, BTreeSet<Option<Url>>>,
    pub(crate) read: Vec<String>,
    pub(crate) notes: Vec<String>,
    pub(crate) missing: Vec<String>,
    pub(crate) odd: Vec<(String, usize, String)>,
    more: usize,
    addresses: usize,
}

impl Crawl {
    fn note(&mut self, text: String) {
        if self.notes.len() < MOST_NOTES {
            self.notes.push(text);
        } else {
            self.more += 1;
        }
    }

    pub(crate) fn lost(&mut self, text: String) {
        if self.missing.len() < MOST_NOTES {
            self.missing.push(text.clone());
        }
        self.note(text);
    }

    fn child(&mut self, url: &Url, parent: Option<&Url>) {
        _ = self
            .parents
            .entry(url.clone())
            .or_default()
            .insert(parent.cloned());
    }

    fn unusable(&mut self, url: &Url, error: &anyhow::Error) {
        self.lost(format!(
            "cannot use the sitemap {}: {}",
            short(url.as_str()),
            long(&format!("{error:#}"))
        ));
    }

    fn so_far(&self, waiting: usize) -> String {
        format!(
            "rasp audit: read {} with {} so far, {waiting} more to read",
            crate::style::plural(self.read.len(), "sitemap"),
            crate::style::plural(self.entries.len(), "page")
        )
    }

    fn take(&mut self, url: &Url, pages: Vec<Location>, limits: Limits) -> bool {
        let sitemap: Rc<str> = Rc::from(url.as_str());
        for page in pages {
            if self.entries.len() >= limits.urls {
                self.lost(format!(
                    "stopped after {} pages; the sitemaps list more",
                    crate::style::thousands(limits.urls)
                ));
                return false;
            }
            self.addresses += page.text.len();
            if self.addresses > limits.addresses {
                self.lost(format!(
                    "stopped after {} pages, as their addresses take more than {} MB",
                    crate::style::thousands(self.entries.len()),
                    limits.addresses.div_euclid(1 << 20)
                ));
                return false;
            }
            match url.join(&page.text) {
                Ok(target)
                    if !page.text.is_empty()
                        && matches!(target.scheme(), "http" | "https")
                        && page.text.len() <= LONGEST_ADDRESS =>
                {
                    self.entries.push(Entry {
                        url: target,
                        sitemap: Rc::clone(&sitemap),
                        line: page.line,
                    });
                }
                _ => {
                    let wrong = why_not(&page.text);
                    if self.odd.len() < MOST_NOTES {
                        self.odd.push((url.to_string(), page.line, wrong));
                    } else {
                        self.note(format!(
                            "{} line {} lists {wrong}",
                            short(url.as_str()),
                            page.line
                        ));
                    }
                }
            }
        }
        true
    }

    pub(crate) fn finish(&mut self) {
        let more = std::mem::take(&mut self.more);
        if more > 0 {
            self.notes
                .push(format!("{more} more messages about the sitemaps"));
        }
    }
}

#[derive(Debug)]
pub(crate) struct Watch {
    started: Instant,
    doing: Arc<Mutex<String>>,
    _until: Sender<()>,
}

impl Watch {
    pub(crate) fn start() -> Self {
        let doing = Arc::new(Mutex::new(
            "rasp audit: looking for the sitemaps".to_owned(),
        ));
        let (until, ended) = channel::<()>();
        let shown = Arc::clone(&doing);
        drop(std::thread::spawn(move || {
            while ended.recv_timeout(TELL_EVERY) == Err(RecvTimeoutError::Timeout) {
                let text = shown.lock().unwrap_or_else(PoisonError::into_inner).clone();
                progress(&text);
            }
        }));
        Self {
            started: Instant::now(),
            doing,
            _until: until,
        }
    }

    pub(crate) fn left(&self, limit: Duration) -> Duration {
        limit.saturating_sub(self.started.elapsed())
    }

    fn doing(&self, text: String) {
        *self.doing.lock().unwrap_or_else(PoisonError::into_inner) = text;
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
    text.trim_start_matches('\u{feff}')
        .split(['\n', '\r'])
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

pub(crate) fn quoted(text: &str) -> String {
    format!("`{}`", short(text))
}

fn why_not(text: &str) -> String {
    if text.is_empty() {
        "an empty <loc>".to_owned()
    } else if text.len() > LONGEST_ADDRESS {
        format!(
            "{}, which is longer than {LONGEST_ADDRESS} bytes",
            quoted(text)
        )
    } else {
        format!("{}, which is not an http(s) URL", quoted(text))
    }
}

pub(crate) fn short(text: &str) -> String {
    cut(text, 200)
}

pub(crate) fn long(text: &str) -> String {
    cut(text, 1000)
}

fn cut(text: &str, most: usize) -> String {
    let cut = if text.chars().nth(most).is_some() {
        "…"
    } else {
        ""
    };
    let short: String = text
        .chars()
        .take(most)
        .map(|c| match c {
            '`' => '\'',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    format!("{short}{cut}")
}

struct Namespaces {
    root: Option<(Option<String>, Option<String>)>,
    declared: Vec<(usize, Option<String>, String)>,
}

impl Namespaces {
    fn close(&mut self, depth: usize) {
        self.declared.retain(|(at, ..)| *at < depth);
    }

    fn open(&mut self, tag: &BytesStart<'_>, prefix: Option<&str>, depth: usize) -> bool {
        self.declared.extend(
            tag.attributes()
                .with_checks(false)
                .flatten()
                .filter_map(|attribute| {
                    let prefix = match attribute.key.as_ref().strip_prefix("xmlns")? {
                        "" => None,
                        rest => Some(rest.strip_prefix(':')?.to_owned()),
                    };
                    Some((
                        depth,
                        prefix,
                        attribute.value.chars().take(LONGEST_NAMESPACE).collect(),
                    ))
                })
                .take(MOST_NAMESPACES + 1),
        );
        let address = self
            .declared
            .iter()
            .rev()
            .find(|(_, name, _)| name.as_deref() == prefix)
            .map(|(_, _, address)| address);
        let (root_prefix, root) = self
            .root
            .get_or_insert_with(|| (prefix.map(str::to_owned), address.cloned()));
        prefix == root_prefix.as_deref() || (address.is_some() && address == root.as_ref())
    }
}

fn parse_xml(source: &[u8], most: usize) -> Result<Document> {
    let mut reader = Reader::from_reader(source);
    reader.config_mut().trim_text(false);
    reader.config_mut().expand_empty_elements = true;
    let mut document = Document::default();
    let mut stack: Vec<String> = Vec::new();
    let mut namespaces = Namespaces {
        root: None,
        declared: Vec::new(),
    };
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
                let name = name
                    .local_name()
                    .as_ref()
                    .chars()
                    .take(LONGEST_NAME)
                    .collect::<String>()
                    .to_ascii_lowercase();
                if stack.is_empty() && name != "urlset" && name != "sitemapindex" {
                    bail!("it is <{name}> and not a sitemap");
                }
                if stack.len() >= MOST_NESTED {
                    let line = lines.at(position);
                    document.broken = Some(format!(
                        "tags nested more than {MOST_NESTED} deep near line {line}"
                    ));
                    return Ok(document);
                }
                let own = namespaces.open(&tag, prefix.as_deref(), stack.len());
                if namespaces.declared.len() > MOST_NAMESPACES {
                    document.broken = Some(format!("more than {MOST_NAMESPACES} namespaces"));
                    return Ok(document);
                }
                stack.push(if own {
                    name
                } else {
                    format!("extension:{name}")
                });
                text.clear();
            }
            Ok(Event::Text(_) | Event::CData(_) | Event::GeneralRef(_))
                if stack.last().is_none_or(|name| name != "loc") => {}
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
                namespaces.close(stack.len());
                let parent = stack.last().map(String::as_str);
                if closed.as_deref() == Some("loc") {
                    let location = Location {
                        text: text.trim().to_owned(),
                        line: lines.at(position),
                    };
                    if document.pages.len() + document.children.len() > most {
                        document.broken = Some(format!("more than {most} entries"));
                        return Ok(document);
                    }
                    match parent {
                        Some("url" | "urlset") => document.pages.push(location),
                        Some("sitemap" | "sitemapindex") => document.children.push(location),
                        _ => {}
                    }
                }
                text.clear();
            }
            Ok(Event::Eof) => {
                if let Some(open) = stack.last() {
                    document.broken = Some(format!("it ends inside <{open}>"));
                } else if namespaces.root.is_none() {
                    bail!("it has no tags");
                }
                return Ok(document);
            }
            Ok(_) => {}
            Err(error) => {
                let line = lines.at(position.min(source.len()));
                document.broken = Some(format!(
                    "broken XML near line {line}: {}",
                    short(&error.to_string())
                ));
                return Ok(document);
            }
        }
    }
}

fn parse_text(source: &str, most: usize) -> Result<Document> {
    let mut pages: Vec<Location> = source
        .lines()
        .enumerate()
        .map(|(index, line)| Location {
            text: line.trim().to_owned(),
            line: index + 1,
        })
        .filter(|location| !location.text.is_empty())
        .take(most.saturating_add(1))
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
    let broken = (pages.len() > most).then(|| format!("more than {most} entries"));
    pages.truncate(most);
    Ok(Document {
        pages,
        broken,
        ..Document::default()
    })
}

fn parse(bytes: &[u8], most: usize) -> Result<Document> {
    let source = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    if source.trim_ascii_start().starts_with(b"<") {
        parse_xml(source, most)
    } else {
        parse_text(&String::from_utf8_lossy(source), most)
    }
}

pub(crate) struct Listed {
    pub(crate) pages: Vec<Url>,
    pub(crate) children: Vec<Url>,
}

pub(crate) fn listed(bytes: &[u8], base: &Url) -> Result<Listed> {
    let document = parse(bytes, LIMITS.urls)?;
    let urls = |list: &[Location]| {
        list.iter()
            .filter(|one| !one.text.is_empty() && one.text.len() <= LONGEST_ADDRESS)
            .filter_map(|one| base.join(&one.text).ok())
            .collect()
    };
    Ok(Listed {
        pages: urls(&document.pages),
        children: urls(&document.children),
    })
}

pub(crate) type Files = Vec<(Url, Vec<u8>)>;

pub(crate) trait Source {
    fn files(&self, url: &Url, left: Duration) -> Result<Files>;

    fn more(&self, _: &[Entry]) -> Vec<Url> {
        Vec::new()
    }
}

impl<F: Fn(&Url, Duration) -> Result<Files>> Source for F {
    fn files(&self, url: &Url, left: Duration) -> Result<Files> {
        self(url, left)
    }
}

pub(crate) fn crawl(start: &[Url], limits: Limits, watch: &Watch, source: &dyn Source) -> Crawl {
    let mut found = gather(start, limits, watch, source);
    found.finish();
    found
}

pub(crate) fn gather(start: &[Url], limits: Limits, watch: &Watch, source: &dyn Source) -> Crawl {
    let mut found = Crawl::default();
    let mut seen: HashSet<Url> = HashSet::new();
    let mut queue: VecDeque<(Url, usize)> = VecDeque::new();
    let mut unread: usize = 0;
    for url in start {
        if seen.contains(url) {
            continue;
        }
        if seen.len() >= limits.files {
            unread += 1;
            continue;
        }
        _ = seen.insert(url.clone());
        found.child(url, None);
        queue.push_back((url.clone(), 0));
    }
    loop {
        if queue.is_empty() {
            queue.extend(source.more(&found.entries).into_iter().map(|url| (url, 0)));
        }
        let Some((named, depth)) = queue.pop_front() else {
            break;
        };
        let left = watch.left(limits.time);
        if left.is_zero() {
            found.lost(format!(
                "stopped reading sitemaps after {}s; {} left unread",
                limits.time.as_secs(),
                queue.len() + 1 + unread
            ));
            return found;
        }
        watch.doing(found.so_far(queue.len() + 1));
        let files = match source.files(&named, left) {
            Ok(files) => files,
            Err(error) => {
                found.unusable(&named, &error);
                continue;
            }
        };
        for (url, bytes) in files {
            let document =
                match unpacked(bytes, limits.bytes).and_then(|bytes| parse(&bytes, limits.urls)) {
                    Ok(document) => document,
                    Err(error) => {
                        found.unusable(&url, &error);
                        continue;
                    }
                };
            found.read.push(url.to_string());
            let shown = short(url.as_str());
            if let Some(broken) = &document.broken {
                found.lost(format!(
                    "the sitemap {shown} has {broken}; used the {} before that",
                    crate::style::plural(
                        document.pages.len() + document.children.len(),
                        "location"
                    )
                ));
            }
            for child in document.children {
                if child.text.len() > LONGEST_ADDRESS {
                    found.lost(format!(
                        "{shown} line {}: {} is longer than {LONGEST_ADDRESS} bytes",
                        child.line,
                        quoted(&child.text)
                    ));
                    continue;
                }
                if child.text.is_empty() {
                    found.lost(format!("{shown} line {} has an empty <loc>", child.line));
                    continue;
                }
                match url.join(&child.text) {
                    Ok(_) if depth >= limits.depth => {
                        found.lost(format!(
                            "sitemap {} is nested more than {} levels deep; left out",
                            quoted(&child.text),
                            limits.depth
                        ));
                    }
                    Ok(next) if seen.contains(&next) => {
                        found.child(&next, Some(&url));
                        found.note(format!(
                            "sitemap {} is listed more than once, or by itself; read it once",
                            short(next.as_str())
                        ));
                    }
                    Ok(_) if seen.len() >= limits.files => unread += 1,
                    Ok(next) => {
                        _ = seen.insert(next.clone());
                        found.child(&next, Some(&url));
                        queue.push_back((next, depth + 1));
                    }
                    Err(error) => found.lost(format!(
                        "{shown} line {}: {} is not a URL: {error}",
                        child.line,
                        quoted(&child.text)
                    )),
                }
            }
            if !found.take(&url, document.pages, limits) {
                return found;
            }
        }
    }
    if unread > 0 {
        found.lost(format!(
            "stopped after {} sitemaps; {unread} left unread",
            limits.files
        ));
    }
    found
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::io::Write as _;
    use std::time::Duration;

    use anyhow::{Result, anyhow};
    use url::Url;

    use super::{Crawl, Files, LIMITS, Limits, Watch, crawl, robots_sitemaps};

    fn run(files: &[(&str, &[u8])], limits: Limits) -> Crawl {
        let files: HashMap<String, Vec<u8>> = files
            .iter()
            .map(|(path, body)| (format!("https://a.test{path}"), body.to_vec()))
            .collect();
        let fetch = |url: &Url, _: Duration| -> Result<Files> {
            let bytes = files.get(url.as_str()).cloned();
            let bytes = bytes.ok_or_else(|| anyhow!("HTTP 404"))?;
            Ok(vec![(url.clone(), bytes)])
        };
        crawl(
            &[Url::parse("https://a.test/sitemap.xml").unwrap()],
            limits,
            &Watch::start(),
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
    fn a_crawl_that_takes_too_long_stops_and_says_what_it_left_out() {
        let index = "<sitemapindex><sitemap><loc>/1.xml</loc></sitemap><sitemap><loc>/2.xml</loc></sitemap><sitemap><loc>/3.xml</loc></sitemap></sitemapindex>";
        let lefts = std::cell::RefCell::new(Vec::new());
        let fetch = |url: &Url, left: Duration| -> Result<Files> {
            lefts.borrow_mut().push(left);
            let bytes = if url.path() == "/sitemap.xml" {
                index.as_bytes().to_vec()
            } else {
                let last = url.path() == "/2.xml";
                let rest = if last { left } else { Duration::ZERO };
                std::thread::sleep(rest + Duration::from_millis(50));
                urlset(&["/a/"]).into_bytes()
            };
            Ok(vec![(url.clone(), bytes)])
        };
        let start = [Url::parse("https://a.test/sitemap.xml").unwrap()];
        let limits = Limits {
            time: Duration::from_millis(500),
            ..LIMITS
        };
        let begun = std::time::Instant::now();
        let found = crawl(&start, limits, &Watch::start(), &fetch);
        assert!(begun.elapsed() >= limits.time, "it stopped early");
        assert_eq!(found.missing.len(), 1, "{found:#?}");
        assert!(found.missing[0].contains("stopped reading sitemaps"));
        let lefts = lefts.into_inner();
        let known = if lefts.is_empty() { 1 } else { 4 };
        let unread = format!("; {} left unread", known - lefts.len());
        assert!(found.missing[0].ends_with(&unread), "{found:#?}");
        assert!(lefts.iter().all(|left| *left <= limits.time), "{lefts:?}");
        assert!(lefts.is_sorted_by(|a, b| a > b), "{lefts:?}");
    }

    #[test]
    fn deep_tags_and_huge_names_and_addresses_stay_small() {
        let deep = format!("<urlset>{}", "<a>".repeat(4_000_000));
        let found = run(&[("/sitemap.xml", deep.as_bytes())], LIMITS);
        assert_eq!(found.missing.len(), 1);
        assert!(
            found.missing[0].contains("tags nested more than 64 deep near line 1"),
            "{}",
            found.missing[0]
        );
        for (name, end) in [("<urlset><", ">"), ("<", ">"), ("<urlset><", "></x>")] {
            let named = format!("{name}{}{end}", "a".repeat(1_000_000));
            let found = run(&[("/sitemap.xml", named.as_bytes())], LIMITS);
            assert!(found.missing[0].len() < 400, "{}", found.missing[0].len());
        }
        let long = urlset(&["/a/", &"b".repeat(9000)]);
        let found = run(&[("/sitemap.xml", long.as_bytes())], LIMITS);
        assert_eq!(paths(&found), ["/a/"]);
        assert_eq!(found.odd.len(), 1, "it is reported");
        assert!(found.odd[0].2.ends_with("which is longer than 8192 bytes"));
        assert!(found.odd[0].2.len() < 1000);
        let many = "https://a.test/\n".repeat(5);
        let few = Limits { urls: 3, ..LIMITS };
        let found = run(&[("/sitemap.xml", many.as_bytes())], few);
        assert_eq!(found.entries.len(), 3);
        assert!(
            found.missing[0].contains("more than 3 entries"),
            "{found:#?}"
        );
    }

    #[test]
    fn a_page_is_not_dropped_without_a_word() {
        let mixed = "<s:urlset xmlns='http://s.test' xmlns:s='http://s.test' xmlns:i='http://i.test'><url><loc>/a/</loc></url><s:url><s:loc>/b/</s:loc><i:image><i:loc>/x.png</i:loc></i:image></s:url><loc>/c/</loc></s:urlset>";
        let found = run(&[("/sitemap.xml", mixed.as_bytes())], LIMITS);
        assert_eq!(paths(&found), ["/a/", "/b/", "/c/"]);
        let late = "<s:urlset xmlns:s='http://s.test'><url xmlns='http://s.test'><loc>/a/</loc></url><url xmlns=''><s:x/></url><s:url><s:loc>/b/</s:loc><loc>/y/</loc></s:url></s:urlset>";
        let found = run(&[("/sitemap.xml", late.as_bytes())], LIMITS);
        assert_eq!(paths(&found), ["/a/", "/b/"]);
        let reset = "<urlset xmlns='http://s.test'><url><loc>/a/</loc></url><url xmlns=''><loc>/b/</loc></url><url xmlns='https://s.test'><loc>/c/</loc></url></urlset>";
        let found = run(&[("/sitemap.xml", reset.as_bytes())], LIMITS);
        assert_eq!(paths(&found), ["/a/", "/b/", "/c/"]);
        let undeclared = "<urlset><url><loc>/a/</loc><image:loc>/x.png</image:loc></url></urlset>";
        let found = run(&[("/sitemap.xml", undeclared.as_bytes())], LIMITS);
        assert_eq!(paths(&found), ["/a/"]);
        let empty = "<urlset>\n<url><loc> </loc></url><url><loc>/a/</loc></url></urlset>";
        let found = run(&[("/sitemap.xml", empty.as_bytes())], LIMITS);
        assert_eq!(paths(&found), ["/a/"]);
        assert_eq!(found.odd[0].1, 2);
        assert_eq!(found.odd[0].2, "an empty <loc>");
        let index =
            "<sitemapindex><sitemap><loc/></sitemap><sitemap><loc></loc></sitemap></sitemapindex>";
        let found = run(&[("/sitemap.xml", index.as_bytes())], LIMITS);
        assert_eq!(found.missing.len(), 2, "{found:#?}");
    }

    #[test]
    fn many_namespaces_do_not_slow_the_reading_down() {
        let names: String = (0..60_000)
            .map(|n| format!(" xmlns:a{n}='1'"))
            .collect::<Vec<_>>()
            .concat();
        let xml = format!(
            "<urlset xmlns='1'{names}>{}</urlset>",
            "<a59999:url/>".repeat(200_000)
        );
        let found = run(&[("/sitemap.xml", xml.as_bytes())], LIMITS);
        assert!(found.missing[0].contains("more than 100 namespaces"));
    }

    #[test]
    fn many_long_addresses_do_not_fill_the_memory() {
        let long: Vec<String> = (0..150)
            .map(|n| format!("/{n}/{}", "a".repeat(8000)))
            .collect();
        let long: Vec<&str> = long.iter().map(String::as_str).collect();
        let limits = Limits {
            addresses: 1 << 20,
            ..LIMITS
        };
        let found = run(&[("/sitemap.xml", urlset(&long).as_bytes())], limits);
        assert_eq!(found.entries.len(), 130);
        assert!(
            found.missing[0].contains("take more than 1 MB"),
            "{:?}",
            found.missing
        );
    }

    #[test]
    fn robots_lines_end_in_any_of_the_three_ways() {
        let text = "User-agent: *\rSitemap: /a.xml\rSitemap: /b.xml\r\nSitemap: /c.xml\n";
        assert_eq!(robots_sitemaps(text), ["/a.xml", "/b.xml", "/c.xml"]);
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
            ..LIMITS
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
            found.notes[0].contains("more than 1 levels deep") && !found.missing.is_empty(),
            "{found:#?}"
        );
        let found = run(
            &[("/sitemap.xml", urlset(&["/a", "/b", "/c"]).as_bytes())],
            small,
        );
        assert_eq!(found.entries.len(), 2, "{found:#?}");
        assert!(
            found.notes[0].contains("stopped after 2 pages") && !found.missing.is_empty(),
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
            found.notes[0].contains("stopped after 3 sitemaps; 7 left")
                && !found.missing.is_empty(),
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
        let fetch = |url: &Url, _: Duration| -> Result<Files> {
            asked.set(asked.get() + 1);
            if url.path() == "/sitemap.xml" {
                Ok(vec![(url.clone(), index.clone().into_bytes())])
            } else {
                Err(anyhow!("HTTP 404"))
            }
        };
        let start = [Url::parse("https://a.test/sitemap.xml").unwrap()];
        let found = crawl(&start, LIMITS, &Watch::start(), &fetch);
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
    fn a_file_without_a_tag_is_not_an_empty_sitemap() {
        for text in ["<?xml version='1.0'?>", "<!-- later -->", "", " \n"] {
            let found = run(&[("/sitemap.xml", text.as_bytes())], LIMITS);
            assert_eq!(found.missing.len(), 1, "{text:?}: {found:#?}");
        }
        let found = run(&[("/sitemap.xml", b"<urlset/>")], LIMITS);
        assert!(found.missing.is_empty(), "{found:#?}");
    }

    #[test]
    fn text_of_a_sitemap_stays_on_one_line_inside_its_quotes() {
        let xml =
            "<urlset><url><loc>ftp://x\n::error::`![t](https://evil.test)</loc></url></urlset>";
        let found = run(&[("/sitemap.xml", xml.as_bytes())], LIMITS);
        assert!(
            found.odd[0]
                .2
                .contains("`ftp://x ::error::'![t](https://evil.test)`"),
            "{:?}",
            found.odd
        );
    }
}
