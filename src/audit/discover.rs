use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Result, anyhow, bail};
use percent_encoding::{AsciiSet, CONTROLS, utf8_percent_encode};
use url::Url;

use super::config::{SitemapSource, WebConfig};
use super::hosts::{Sitemaps, public_origin};
use super::live::{self, Headers, REQUEST_WITHIN, Status, same_site};
use super::markup::{self, Kind};
use super::pages::{
    Choice, LeftOut, ListedPage, Page, Reason, choose, display_path, key, read_list,
};
use super::serve::{below, resolve};
use super::sitemap::{self, Crawl, Files, LIMITS, LONGEST_ADDRESS, Watch};
use super::static_audit::excludes;

pub(crate) const MISSING: &str = "sitemap-missing-page";
pub(crate) const UNLISTED: &str = "sitemap-unlisted-page";
const MOST_REASONS: usize = 10;
const GUESSES: [&str; 6] = [
    "sitemap.xml",
    "sitemap-index.xml",
    "sitemap_index.xml",
    "sitemap.xml.gz",
    "sitemap-index.xml.gz",
    "sitemap.txt",
];
const ERROR_PAGES: [&str; 6] = [
    "404.html",
    "404/index.html",
    "500.html",
    "500/index.html",
    "200.html",
    "_error.html",
];
const MOUNT_PROBES: usize = 40;
const LONGEST_ROBOTS: u64 = 1 << 20;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Kindred {
    Folder(Folder),
    Live { origin: Url },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Folder {
    pub(crate) dir: PathBuf,
    pub(crate) mount: String,
}

fn kind_of(file: &Path, shown: &str) -> Kind {
    std::fs::read(file).map_or(Kind::Page, |bytes| {
        markup::kind(&markup::decoded(&bytes), shown)
    })
}

impl Folder {
    pub(crate) fn file(&self, address: &str) -> Option<PathBuf> {
        below(&self.mount, address).and_then(|path| resolve(&self.dir, path))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Site {
    pub(crate) shown: String,
    pub(crate) place: Kindred,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Mismatch {
    pub(crate) rule: &'static str,
    pub(crate) path: String,
    pub(crate) line: usize,
    pub(crate) message: String,
}

#[derive(Debug, Default)]
pub(crate) struct Found {
    pub(crate) sites: Vec<Site>,
    pub(crate) pages: Vec<Page>,
    pub(crate) left_out: Vec<LeftOut>,
    pub(crate) notes: Vec<String>,
    pub(crate) sitemaps: Vec<String>,
    pub(crate) mismatches: Vec<Mismatch>,
}

#[derive(Debug)]
pub(crate) enum Target {
    Url(Url),
    Dir(PathBuf),
}

#[derive(Debug)]
pub(crate) struct Request<'a> {
    pub(crate) targets: &'a [Target],
    pub(crate) only: &'a [String],
    pub(crate) web: &'a WebConfig,
    pub(crate) headers: &'a Headers,
    pub(crate) root: &'a Path,
}

pub(crate) fn relative(path: &Path, root: &Path) -> String {
    crate::engine::relative(root, path)
}

pub(crate) fn html_files(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = ignore::WalkBuilder::new(dir)
        .standard_filters(false)
        .hidden(false)
        .build()
        .filter_map(std::result::Result::ok)
        .filter(|entry| entry.file_type().is_some_and(|kind| !kind.is_dir()))
        .map(ignore::DirEntry::into_path)
        .filter(|path| {
            path.extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("html") || e.eq_ignore_ascii_case("htm"))
        })
        .filter(|path| path.is_file())
        .collect();
    files.sort();
    files
}

fn linked_folders(dir: &Path) -> Vec<PathBuf> {
    let mut links: Vec<PathBuf> = ignore::WalkBuilder::new(dir)
        .standard_filters(false)
        .hidden(false)
        .build()
        .filter_map(std::result::Result::ok)
        .filter(|entry| entry.depth() > 0 && entry.path_is_symlink())
        .map(ignore::DirEntry::into_path)
        .filter(|path| path.is_dir() && !html_files(&path.join("")).is_empty())
        .collect();
    links.sort();
    links
}

const IN_PATH: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'"')
    .add(b'#')
    .add(b'%')
    .add(b'<')
    .add(b'>')
    .add(b'?')
    .add(b'`')
    .add(b'{')
    .add(b'}');

fn encoded(path: &str) -> String {
    utf8_percent_encode(path, IN_PATH).to_string()
}

fn prefixes(path: &str) -> Vec<String> {
    let mut all = vec![String::new()];
    let mut prefix = String::new();
    for part in path.split('/').filter(|part| !part.is_empty()) {
        prefix = format!("{prefix}/{part}");
        all.push(prefix.clone());
    }
    all.retain(|prefix| prefix.is_empty() || prefix != path);
    all
}

fn inside(dir: &Path, path: &str) -> Option<PathBuf> {
    prefixes(path)
        .iter()
        .find_map(|prefix| resolve(dir, below(prefix, path)?))
}

fn best_mount<'a>(dir: &Path, paths: impl Iterator<Item = &'a str>) -> Option<String> {
    let mut votes: BTreeMap<String, usize> = BTreeMap::new();
    for path in paths {
        let found = prefixes(path)
            .into_iter()
            .find(|prefix| below(prefix, path).is_some_and(|rest| resolve(dir, rest).is_some()));
        if let Some(prefix) = found {
            *votes.entry(prefix).or_default() += 1;
        }
    }
    votes
        .into_iter()
        .max_by(|(a, votes_a), (b, votes_b)| {
            votes_a.cmp(votes_b).then_with(|| b.len().cmp(&a.len()))
        })
        .map(|(prefix, _)| prefix)
}

fn mount_of(dir: &Path, files: &[PathBuf]) -> String {
    let mut links: BTreeSet<String> = BTreeSet::new();
    let step = files.len().div_ceil(MOUNT_PROBES).max(1);
    for file in files.iter().step_by(step) {
        let Ok(bytes) = std::fs::read(file) else {
            continue;
        };
        let source = markup::decoded(&bytes);
        for tag in markup::tags(&source, &|name| matches!(name, "link" | "script" | "img")) {
            links.extend(
                tag.get("href")
                    .or_else(|| tag.get("src"))
                    .filter(|link| {
                        link.starts_with('/') && !link.starts_with("//") && !link.ends_with('/')
                    })
                    .map(str::to_owned),
            );
        }
    }
    best_mount(dir, links.iter().map(String::as_str)).unwrap_or_default()
}

fn file_url(path: &Path) -> Result<Url> {
    Url::from_file_path(path).map_err(|()| anyhow!("{} is not absolute", path.display()))
}

fn regular(path: &Path, limit: u64) -> Result<Vec<u8>> {
    if !std::fs::metadata(path)?.is_file() {
        bail!("it is not a regular file");
    }
    let mut bytes = Vec::new();
    let file = std::fs::File::open(path)?;
    let read = file.take(limit.saturating_add(1)).read_to_end(&mut bytes)?;
    if u64::try_from(read).unwrap_or(u64::MAX) > limit {
        bail!("it is larger than {} MB", limit.div_euclid(1 << 20));
    }
    Ok(bytes)
}

fn robots_in(dir: &Path) -> (Vec<PathBuf>, Vec<String>) {
    let path = dir.join("robots.txt");
    let text = match regular(&path, LONGEST_ROBOTS) {
        Ok(bytes) => markup::decoded(&bytes),
        Err(_) if !path.exists() => return (Vec::new(), Vec::new()),
        Err(error) => {
            let note = format!("cannot read robots.txt, which may name sitemaps: {error}");
            return (Vec::new(), vec![note]);
        }
    };
    let (mut found, mut gone) = (Vec::new(), Vec::new());
    for line in sitemap::robots_sitemaps(&text) {
        let path = Url::parse(&line).map_or_else(|_| line.clone(), |url| url.path().to_owned());
        match inside(dir, &path) {
            Some(path) => found.push(path),
            None => gone.push(format!(
                "robots.txt names the sitemap {}, which is not in the folder",
                sitemap::quoted(&line)
            )),
        }
    }
    (found, gone)
}

fn within(path: &Path, folders: &[&Path]) -> bool {
    std::fs::canonicalize(path).is_ok_and(|path| {
        folders
            .iter()
            .filter_map(|folder| std::fs::canonicalize(folder).ok())
            .any(|folder| path.starts_with(folder))
    })
}

fn folder_crawl(dir: &Path, given: Option<&Path>) -> Result<Option<Crawl>> {
    let (mut start, gone) = given.map_or_else(
        || robots_in(dir),
        |path| (vec![path.to_path_buf()], Vec::new()),
    );
    if start.is_empty() {
        start.extend(
            GUESSES
                .iter()
                .map(|name| dir.join(name))
                .find(|path| path.is_file()),
        );
    }
    if start.is_empty() && gone.is_empty() {
        return Ok(None);
    }
    let start = start
        .iter()
        .map(|path| file_url(path))
        .collect::<Result<Vec<_>>>()?;
    let folders: Vec<&Path> = std::iter::once(dir)
        .chain(given.and_then(Path::parent))
        .collect();
    let fetch = |url: &Url, _: Duration| -> Result<Files> {
        let local = (url.scheme() == "file")
            .then(|| url.to_file_path().ok())
            .flatten()
            .filter(|path| start.contains(url) || within(path, &folders));
        let path = local
            .or_else(|| inside(dir, url.path()))
            .ok_or_else(|| anyhow!("the folder has no such file"))?;
        Ok(vec![(url.clone(), regular(&path, LIMITS.bytes)?)])
    };
    let mut crawl = sitemap::crawl(&start, LIMITS, &Watch::start(), &fetch);
    let shown = |url: &str| {
        Url::parse(url)
            .ok()
            .and_then(|url| url.to_file_path().ok().or_else(|| inside(dir, url.path())))
            .map_or_else(
                || url.to_owned(),
                |path| path.to_string_lossy().into_owned(),
            )
    };
    for entry in &mut crawl.entries {
        entry.sitemap = shown(&entry.sitemap).into();
    }
    for read in &mut crawl.read {
        *read = shown(read);
    }
    crawl.notes.extend(gone);
    for (sitemap, ..) in &mut crawl.odd {
        *sitemap = shown(sitemap);
    }
    let base = file_url(dir)?.to_string();
    for note in &mut crawl.notes {
        *note = note.replace(&format!("{base}/"), "");
    }
    Ok(Some(crawl))
}

fn address(url: &Url) -> String {
    url.query().map_or_else(
        || url.path().to_owned(),
        |query| format!("{}?{query}", url.path()),
    )
}

fn page(site: usize, path: String, file: Option<PathBuf>) -> Page {
    Page {
        label: path.clone(),
        url: path.clone(),
        path,
        group: String::new(),
        file,
        site,
        name: None,
        form_factors: Vec::new(),
        budgets: None,
    }
}

struct Builder<'a> {
    request: &'a Request<'a>,
    found: Found,
    seen: HashMap<(usize, String), usize>,
    files: HashMap<(usize, PathBuf), usize>,
}

impl Builder<'_> {
    fn known(&self, page: &Page) -> Option<usize> {
        let by_file = page
            .file
            .as_ref()
            .filter(|_| !page.path.contains('?'))
            .and_then(|file| self.files.get(&(page.site, file.clone())));
        by_file
            .or_else(|| self.seen.get(&(page.site, key(&page.path))))
            .copied()
    }

    fn add(&mut self, page: Page) {
        if self.known(&page).is_some() {
            return;
        }
        let position = self.found.pages.len();
        if let Some(file) = page.file.as_ref().filter(|_| !page.path.contains('?')) {
            _ = self.files.insert((page.site, file.clone()), position);
        }
        _ = self.seen.insert((page.site, key(&page.path)), position);
        self.found.pages.push(page);
    }

    fn leave_out(&mut self, reason: Reason, page: String) {
        self.found.left_out.push(LeftOut {
            reason,
            group: String::new(),
            page,
        });
    }

    fn odd(&mut self, entries: Vec<(String, usize, String)>) {
        for (sitemap, line, text) in entries {
            self.leave_out(Reason::NotUrl, text.clone());
            self.found.mismatches.push(Mismatch {
                rule: MISSING,
                path: if sitemap.contains("://") {
                    sitemap
                } else {
                    relative(Path::new(&sitemap), self.request.root)
                },
                line,
                message: format!("the sitemap lists {text}"),
            });
        }
    }

    fn folder(&mut self, dir: &Path) -> Result<()> {
        let web = self.request.web;
        let site = self.found.sites.len();
        let html = html_files(dir);
        let mut given: Vec<String> = self.request.only.to_vec();
        if given.is_empty() {
            given.clone_from(&web.pages);
        }
        let only_given =
            !self.request.only.is_empty() || (!given.is_empty() && web.sitemap.is_none());
        let mut crawl = match &web.sitemap {
            _ if only_given => None,
            Some(SitemapSource::Switch(false)) => None,
            Some(SitemapSource::At(at)) => {
                if at.contains("://") {
                    bail!(
                        "sitemap = \"{at}\" is a URL, but {} is a folder; name the sitemap file in it, or audit the URL of the site",
                        relative(dir, self.request.root)
                    );
                }
                let path = [self.request.root.join(at), dir.join(at)]
                    .into_iter()
                    .find(|path| path.is_file())
                    .ok_or_else(|| {
                        anyhow!("the sitemap {at} does not exist; build the site first")
                    })?;
                folder_crawl(dir, Some(&path))?
            }
            Some(SitemapSource::Switch(true)) | None => folder_crawl(dir, None)?,
        };
        if let Some(crawl) = &mut crawl {
            self.odd(std::mem::take(&mut crawl.odd));
        }
        let origin = crawl
            .as_ref()
            .and_then(|crawl| public_origin(&crawl.entries, None));
        let mount = origin
            .as_ref()
            .zip(crawl.as_ref())
            .and_then(|(origin, crawl)| {
                best_mount(
                    dir,
                    crawl
                        .entries
                        .iter()
                        .filter(|entry| same_site(&entry.url, origin))
                        .map(|entry| entry.url.path())
                        .filter(|path| {
                            path.trim_matches('/').contains('/') || !path.ends_with('/')
                        }),
                )
            })
            .filter(|mount| !mount.is_empty())
            .unwrap_or_else(|| mount_of(dir, &html));
        self.found.sites.push(Site {
            shown: relative(dir, self.request.root),
            place: Kindred::Folder(Folder {
                dir: dir.to_path_buf(),
                mount: mount.clone(),
            }),
        });
        for path in given {
            let path = display_path(&path);
            let file = resolve(dir, &path);
            self.add(page(site, path, file));
        }
        if only_given {
            return Ok(());
        }
        for link in linked_folders(dir) {
            self.leave_out(Reason::Linked, format!("/{}/", relative(&link, dir)));
        }
        let unread = crawl.as_ref().map(|crawl| crawl.notes.clone());
        if let Some((crawl, origin)) = crawl.zip(origin) {
            let incomplete = !crawl.missing.is_empty();
            self.folder_entries(dir, &mount, crawl, &origin);
            if self.found.pages.iter().any(|page| page.site == site) {
                if incomplete {
                    self.found.notes.push(
                        "a part of the sitemap could not be read, so every HTML page of the folder is audited"
                            .to_owned(),
                    );
                    self.every_file(dir, &html, site);
                    return Ok(());
                }
                return self.unlisted(dir, &html, site);
            }
            self.found.notes.push(format!(
                "none of the pages in the sitemap is in {}, so every HTML page of the folder is audited",
                relative(dir, self.request.root)
            ));
        } else if let Some(notes) = unread {
            self.found.notes.extend(notes);
            self.found.notes.push(
                "the sitemap lists no pages, so every HTML page of the folder is audited"
                    .to_owned(),
            );
        }
        self.every_file(dir, &html, site);
        Ok(())
    }

    fn folder_entries(&mut self, dir: &Path, mount: &str, crawl: Crawl, origin: &Url) {
        let site = self.found.sites.len() - 1;
        let root = self.request.root;
        self.found.notes.extend(crawl.notes);
        self.found.sitemaps.extend(
            crawl
                .read
                .iter()
                .map(|read| relative(Path::new(read), root)),
        );
        for entry in crawl.entries {
            if !same_site(&entry.url, origin) {
                self.leave_out(Reason::OtherSite, entry.url.to_string());
                continue;
            }
            let whole = address(&entry.url);
            let path = display_path(below(mount, &whole).unwrap_or(&whole));
            if let Some(file) = resolve(dir, &path) {
                self.add(page(site, path, Some(file)));
                continue;
            }
            self.leave_out(Reason::Missing, path);
            self.found.mismatches.push(Mismatch {
                rule: MISSING,
                path: relative(Path::new(&*entry.sitemap), root),
                line: entry.line,
                message: format!(
                    "the sitemap lists {}, but {} has no such page",
                    entry.url,
                    relative(dir, root)
                ),
            });
        }
    }

    fn unlisted(&mut self, dir: &Path, html: &[PathBuf], site: usize) -> Result<()> {
        let skip = excludes(&self.request.web.static_audit)?;
        for file in html {
            let shown = relative(file, dir);
            let real = file.canonicalize().unwrap_or_else(|_| file.clone());
            let path = display_path(&encoded(&shown));
            if self.seen.contains_key(&(site, key(&path))) {
                continue;
            }
            if self.files.contains_key(&(site, real.clone())) {
                if file.is_symlink() {
                    self.leave_out(Reason::Same, path);
                }
                continue;
            }
            if ERROR_PAGES.contains(&shown.as_str()) {
                self.leave_out(Reason::ErrorPage, path);
                continue;
            }
            let reason = match kind_of(file, &shown) {
                Kind::Fragment => Reason::Fragment,
                Kind::Redirect => Reason::Redirect,
                Kind::Copy => Reason::Copy,
                Kind::Unindexed => Reason::Unindexed,
                Kind::Page => Reason::Unlisted,
            };
            if path == "/" && reason == Reason::Unlisted {
                self.add(page(site, path, Some(real)));
            } else {
                self.leave_out(reason, path);
            }
            if reason != Reason::Unlisted || skip.is_match(&shown) {
                continue;
            }
            self.found.mismatches.push(Mismatch {
                rule: UNLISTED,
                path: relative(file, self.request.root),
                line: 1,
                message: "this page is not in the sitemap; list it, or mark the page noindex"
                    .to_owned(),
            });
        }
        Ok(())
    }

    fn every_file(&mut self, dir: &Path, html: &[PathBuf], site: usize) {
        let mut files: Vec<(String, &PathBuf)> = html
            .iter()
            .map(|file| (relative(file, dir), file))
            .collect();
        files.sort_by_cached_key(|(shown, _)| display_path(shown));
        for (shown, file) in files {
            let path = display_path(&encoded(&shown));
            if ERROR_PAGES.contains(&shown.as_str()) {
                self.leave_out(Reason::ErrorPage, path);
                continue;
            }
            match kind_of(file, &shown) {
                Kind::Fragment => self.leave_out(Reason::Fragment, path),
                Kind::Redirect => self.leave_out(Reason::Redirect, path),
                Kind::Page | Kind::Copy | Kind::Unindexed => {
                    let before = self.found.pages.len();
                    self.add(page(site, path.clone(), Some(file.clone())));
                    if self.found.pages.len() == before
                        && !self.files.contains_key(&(site, file.clone()))
                    {
                        self.leave_out(Reason::Same, path);
                    }
                }
            }
        }
    }

    fn live(&mut self, origin: &Url, given: &[&Url]) -> Result<()> {
        let site = self.found.sites.len();
        self.found.sites.push(Site {
            shown: live::origin(origin),
            place: Kindred::Live {
                origin: origin.clone(),
            },
        });
        if !self.request.only.is_empty() {
            for path in self.request.only {
                self.add(page(site, display_path(path), None));
            }
            return Ok(());
        }
        for url in given {
            self.add(page(site, address(url), None));
        }
        let folders = |target: &Target| matches!(target, Target::Dir(_));
        if !self.request.targets.iter().any(folders) {
            for path in &self.request.web.pages {
                self.add(page(site, display_path(path), None));
            }
        }
        let watch = Watch::start();
        let mut asked = None;
        let start = match &self.request.web.sitemap {
            Some(SitemapSource::Switch(true)) => self.live_start(origin, given, &watch)?,
            Some(SitemapSource::At(at)) => {
                let url = origin
                    .join(at)
                    .map_err(|error| anyhow!("sitemap = \"{at}\" is not a URL: {error}"))?;
                asked = Some(url.clone());
                vec![url]
            }
            Some(SitemapSource::Switch(false)) | None => return Ok(()),
        };
        let sitemaps = Sitemaps::new(origin, self.request.headers, asked.as_ref());
        let mut crawl = sitemap::gather(&start, LIMITS, &watch, &sitemaps);
        let public = public_origin(&crawl.entries, Some(origin)).unwrap_or_else(|| origin.clone());
        sitemaps.settle(&mut crawl, &public);
        drop(watch);
        if crawl.entries.is_empty() {
            bail!(
                "found no pages in a sitemap of {}{}; pass --sitemap=URL, or list pages with urls-from",
                live::origin(origin),
                crawl
                    .notes
                    .iter()
                    .fold(String::new(), |text, note| format!("{text}\n  {note}"))
            );
        }
        if !crawl.missing.is_empty() {
            bail!(
                "a part of {} would be left out of the audit; repair its sitemaps, pass one that works with --sitemap=URL, or list pages with urls-from{}",
                live::origin(origin),
                crawl
                    .missing
                    .iter()
                    .take(MOST_REASONS)
                    .fold(String::new(), |text, reason| format!("{text}\n  {reason}"))
            );
        }
        self.odd(crawl.odd);
        self.found.notes.extend(crawl.notes);
        self.found.sitemaps.extend(crawl.read);
        for entry in crawl.entries {
            if same_site(&entry.url, &public) {
                self.add(page(site, address(&entry.url), None));
            } else {
                self.leave_out(Reason::OtherSite, entry.url.to_string());
            }
        }
        Ok(())
    }

    fn live_start(&self, origin: &Url, given: &[&Url], watch: &Watch) -> Result<Vec<Url>> {
        let within = || watch.left(LIMITS.time).min(REQUEST_WITHIN);
        let robots = robots_text(live::get(
            &origin.join("/robots.txt")?,
            self.request.headers,
            LONGEST_ROBOTS,
            within(),
        ))?;
        let named = sitemap::robots_sitemaps(&robots)
            .iter()
            .map(|line| {
                if line.len() > LONGEST_ADDRESS {
                    bail!(
                        "the robots.txt of {} names the sitemap {}, which is longer than {LONGEST_ADDRESS} bytes; repair it, or pass --sitemap=URL",
                        live::origin(origin),
                        sitemap::quoted(line)
                    );
                }
                origin.join(line).map_err(|error| {
                    anyhow!(
                        "the robots.txt of {} names the sitemap {}, which is not a URL: {error}; repair it, or pass --sitemap=URL",
                        live::origin(origin),
                        sitemap::quoted(line)
                    )
                })
            })
            .collect::<Result<Vec<Url>>>()?;
        if !named.is_empty() {
            return Ok(named);
        }
        let mut folders: Vec<Url> = Vec::new();
        for url in given.iter().copied().chain(std::iter::once(origin)) {
            if let Ok(folder) = url.join("./")
                && !folders.contains(&folder)
            {
                folders.push(folder);
            }
        }
        let mut tried = Vec::new();
        for url in folders
            .iter()
            .flat_map(|folder| GUESSES.iter().filter_map(|name| folder.join(name).ok()))
        {
            match live::get(&url, self.request.headers, LIMITS.bytes, within()) {
                Ok(bytes) if markup::is_html(&bytes) => {
                    tried.push(format!("\n  {url} is an HTML page"));
                }
                Ok(_) => return Ok(vec![url]),
                Err(error) => tried.push(format!("\n  {error:#}")),
            }
        }
        bail!(
            "found no sitemap of {}; pass --sitemap=URL, list pages with urls-from, or pass --header-env when the site needs a header{}",
            live::origin(origin),
            tried.concat()
        );
    }

    fn listed(&mut self, item: ListedPage) -> Result<()> {
        let absolute = Url::parse(&item.url)
            .ok()
            .filter(|url| matches!(url.scheme(), "http" | "https"));
        let site = match &absolute {
            Some(url) => self.live_site(url),
            None => self
                .found
                .sites
                .iter()
                .position(|site| matches!(site.place, Kindred::Folder(_)))
                .or_else(|| (!self.found.sites.is_empty()).then_some(0))
                .ok_or_else(|| {
                    anyhow!(
                        "`{}` in urls-from is a path, so rasp needs the site it belongs to: pass a folder or a URL, or set dir or urls under [audit.web]",
                        item.url
                    )
                })?,
        };
        let path = absolute
            .as_ref()
            .map_or_else(|| display_path(&item.url), address);
        let file = match self.found.sites.get(site).map(|site| &site.place) {
            Some(Kindred::Folder(folder)) => resolve(&folder.dir, &path),
            _ => None,
        };
        let mut wanted = page(site, path, file);
        wanted.name = item.name;
        wanted.form_factors = item.form_factors.unwrap_or_default();
        wanted.budgets = item.budgets;
        let known = self
            .known(&wanted)
            .and_then(|position| self.found.pages.get_mut(position));
        if let Some(known) = known {
            known.name = wanted.name.or_else(|| known.name.take());
            if !wanted.form_factors.is_empty() {
                known.form_factors = wanted.form_factors;
            }
            known.budgets = wanted.budgets.or_else(|| known.budgets.take());
        } else {
            self.add(wanted);
        }
        Ok(())
    }

    fn live_site(&mut self, url: &Url) -> usize {
        let known = self.found.sites.iter().position(|site| {
            matches!(&site.place, Kindred::Live { origin } if live::origin(origin) == live::origin(url))
        });
        known.unwrap_or_else(|| {
            let origin = url.join("/").unwrap_or_else(|_| url.clone());
            if !self.request.headers.is_empty() && !self.request.headers.go_to(url) {
                self.found.notes.push(format!(
                    "the --header-env values are not sent to {}, which only a urls-from file names; name it where you name the audited site: on the command line, or in urls under [audit.web]",
                    live::origin(url)
                ));
            }
            self.found.sites.push(Site {
                shown: live::origin(url),
                place: Kindred::Live { origin },
            });
            self.found.sites.len() - 1
        })
    }
}

fn robots_text(answer: Result<Vec<u8>>) -> Result<String> {
    match answer {
        Ok(bytes) => Ok(markup::decoded(&bytes)),
        Err(error)
            if error
                .downcast_ref::<Status>()
                .is_some_and(|status| (400..500).contains(&status.0) && status.0 != 429) =>
        {
            Ok(String::new())
        }
        Err(error) => Err(error.context(
            "the robots.txt of the site, which may name its sitemaps, could not be read; repair it, or pass --sitemap=URL",
        )),
    }
}

pub(crate) fn discover(request: &Request<'_>) -> Result<Found> {
    let mut builder = Builder {
        request,
        found: Found::default(),
        seen: HashMap::new(),
        files: HashMap::new(),
    };
    let mut origins: Vec<Url> = Vec::new();
    for target in request.targets {
        match target {
            Target::Dir(dir) => builder.folder(dir)?,
            Target::Url(url) => {
                let origin = url.join("/")?;
                if origins.contains(&origin) {
                    continue;
                }
                let given: Vec<&Url> = request
                    .targets
                    .iter()
                    .filter_map(|other| match other {
                        Target::Url(other) if live::origin(other) == live::origin(url) => {
                            Some(other)
                        }
                        _ => None,
                    })
                    .collect();
                builder.live(&origin, &given)?;
                origins.push(origin);
            }
        }
    }
    if request.only.is_empty() {
        for shown in &request.web.urls_from {
            for item in read_list(&request.root.join(shown), shown)? {
                builder.listed(item)?;
            }
        }
    }
    let mut found = builder.found;
    let several = found.sites.len() > 1;
    for page in &mut found.pages {
        let Some(site) = found.sites.get(page.site) else {
            continue;
        };
        if let Kindred::Live { origin } = &site.place {
            page.url = format!("{}{}", live::origin(origin), page.path);
        }
        if several {
            page.label = format!("{}{}", site.shown.trim_end_matches('/'), page.path);
        }
    }
    let choice = Choice {
        include: request.web.include.clone(),
        exclude: request.web.exclude.clone(),
        sample: request.web.sample.map(std::num::NonZeroUsize::get),
    };
    found.pages = choose(
        std::mem::take(&mut found.pages),
        &choice,
        &mut found.left_out,
    )?;
    Ok(found)
}

#[cfg(test)]
mod tests;
