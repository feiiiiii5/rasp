use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, anyhow, bail};
use globset::{GlobBuilder, GlobSet, GlobSetBuilder};
use percent_encoding::percent_decode_str;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use super::config::{Budgets, FormFactor};

const ROOT_SIBLINGS: usize = 20;
const LEAF_SIBLINGS: usize = 2;
const BRANCH_SIBLINGS: usize = 3;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Page {
    pub(crate) label: String,
    pub(crate) url: String,
    pub(crate) path: String,
    pub(crate) group: String,
    pub(crate) file: Option<PathBuf>,
    pub(crate) site: usize,
    pub(crate) name: Option<String>,
    pub(crate) form_factors: Vec<FormFactor>,
    pub(crate) budgets: Option<Budgets>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Reason {
    Sample,
    Include,
    Exclude,
    OtherSite,
    Missing,
    Redirect,
    Copy,
    Unindexed,
    Unlisted,
    Fragment,
    ErrorPage,
    Same,
    Linked,
    NotUrl,
}

impl Reason {
    pub(crate) const fn text(self) -> &'static str {
        match self {
            Self::Sample => "left out by the sample",
            Self::Include => "not matched by include",
            Self::Exclude => "matched by exclude",
            Self::OtherSite => "in the sitemap but on another host",
            Self::Missing => "in the sitemap but not in the folder",
            Self::Redirect => "only redirecting to another page",
            Self::Copy => "naming another page as the canonical one",
            Self::Unindexed => "marked noindex and not in the sitemap",
            Self::Unlisted => "in the folder but not in the sitemap",
            Self::Fragment => "no whole HTML page, with neither a doctype nor a title",
            Self::ErrorPage => "the error page of the site",
            Self::Linked => "in a linked folder, which rasp does not follow",
            Self::Same => "the same as another page, under a second name",
            Self::NotUrl => "in the sitemap but not a URL",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub(crate) struct LeftOut {
    pub(crate) reason: Reason,
    pub(crate) group: String,
    pub(crate) page: String,
}

#[derive(Debug, Clone, JsonSchema)]
#[schemars(untagged)]
pub(crate) enum Listed {
    #[schemars(description = "An http(s) URL, or a path of the audited site such as /pricing/")]
    Address(String),
    #[schemars(description = "A page with its own settings")]
    Page(ListedPage),
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub(crate) struct ListedPage {
    #[schemars(description = "An http(s) URL, or a path of the audited site such as /pricing/")]
    pub(crate) url: String,
    #[schemars(description = "The name reports show next to the page")]
    pub(crate) name: Option<String>,
    #[schemars(description = "Form factors for this page instead of the configured ones")]
    pub(crate) form_factors: Option<Vec<FormFactor>>,
    #[schemars(description = "Budgets that override [audit.web.budgets] for this page")]
    pub(crate) budgets: Option<Budgets>,
}

impl From<Listed> for ListedPage {
    fn from(listed: Listed) -> Self {
        match listed {
            Listed::Address(url) => Self {
                url,
                name: None,
                form_factors: None,
                budgets: None,
            },
            Listed::Page(page) => page,
        }
    }
}

pub(crate) fn listed_schema_text() -> String {
    let mut schema = schemars::schema_for!(Vec<Listed>).to_value();
    if let Some(fields) = schema.as_object_mut() {
        for (key, value) in [
            ("$id", "https://rasp.pulkit.page/schemas/audit-urls-v1.json"),
            ("title", "Audit URLs"),
            (
                "description",
                "A file for urls-from under [audit.web]: more pages for rasp audit web, as a list of URLs, paths and objects",
            ),
        ] {
            drop(fields.insert(key.to_owned(), value.into()));
        }
    }
    let mut text = serde_json::to_string_pretty(&schema).unwrap_or_default();
    text.push('\n');
    text
}

pub(crate) fn read_list(path: &Path, shown: &str) -> Result<Vec<ListedPage>> {
    let text = crate::engine::read_text(path)
        .with_context(|| format!("cannot read {shown}, listed in urls-from"))?;
    let text = text.trim_start_matches('\u{feff}');
    if !text.trim_start().starts_with('[') {
        return Ok(text
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
            .map(|line| Listed::Address(line.to_owned()).into())
            .collect());
    }
    let items: Vec<serde_json::Value> =
        serde_json::from_str(text).with_context(|| format!("{shown} is not valid JSON"))?;
    items
        .into_iter()
        .enumerate()
        .map(|(index, item)| {
            let page = ListedPage::from(match item {
                serde_json::Value::String(url) => Listed::Address(url),
                object => serde_json::from_value(object)
                    .map(Listed::Page)
                    .map_err(|error| anyhow!("{shown}: entry {}: {error}", index + 1))?,
            });
            if let Some(budgets) = &page.budgets {
                budgets
                    .validate()
                    .with_context(|| format!("{shown}: entry {}", index + 1))?;
            }
            Ok(page)
        })
        .collect()
}

pub(crate) fn decoded(text: &str) -> String {
    percent_decode_str(text).decode_utf8_lossy().into_owned()
}

pub(crate) fn split_query(address: &str) -> (&str, Option<&str>) {
    let address = address
        .split_once('#')
        .map_or(address, |(before, _)| before);
    address
        .split_once('?')
        .map_or((address, None), |(path, query)| (path, Some(query)))
}

pub(crate) fn key(address: &str) -> String {
    let (path, query) = split_query(address);
    let path = decoded(path);
    let path = path.strip_suffix("/index.html").unwrap_or(&path);
    let segments: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    let joined = format!("/{}", segments.join("/"));
    match query.filter(|query| !query.is_empty()) {
        Some(query) => format!("{joined}?{query}"),
        None => joined,
    }
}

pub(crate) fn display_path(address: &str) -> String {
    let (path, query) = split_query(address);
    let path = if path.starts_with('/') {
        path.to_owned()
    } else {
        format!("/{path}")
    };
    let path = path
        .strip_suffix("/index.html")
        .map_or_else(|| path.clone(), |folder| format!("{folder}/"));
    match query.filter(|query| !query.is_empty()) {
        Some(query) => format!("{path}?{query}"),
        None => path,
    }
}

fn variable(segment: &str) -> bool {
    let digits = segment.chars().filter(char::is_ascii_digit).count();
    digits > 0
        && segment
            .chars()
            .all(|c| c.is_ascii_digit() || matches!(c, '-' | '.' | '_' | 'v'))
}

fn segments(path: &str) -> Vec<&str> {
    split_query(path)
        .0
        .split('/')
        .filter(|part| !part.is_empty())
        .collect()
}

type Tails<'a> = HashMap<(&'a [&'a str], &'a [&'a str]), BTreeSet<&'a str>>;

fn alike_folders<'a>(split: &'a [Vec<&'a str>]) -> BTreeSet<&'a [&'a str]> {
    let mut tails = Tails::new();
    let folders = || {
        split.iter().flat_map(|parts| {
            (0..parts.len().saturating_sub(1)).filter_map(|index| {
                Some((
                    parts.get(..index)?,
                    *parts.get(index)?,
                    parts.get(index + 1..)?,
                    parts.get(..=index)?,
                ))
            })
        })
    };
    for (before, folder, after, _) in folders() {
        _ = tails.entry((before, after)).or_default().insert(folder);
    }
    let mut shared: BTreeMap<&[&str], (usize, usize)> = BTreeMap::new();
    for (before, _, after, whole) in folders() {
        let known = tails
            .get(&(before, after))
            .is_some_and(|names| names.len() >= BRANCH_SIBLINGS);
        let (same, all) = shared.entry(whole).or_default();
        *same += usize::from(known);
        *all += 1;
    }
    shared
        .into_iter()
        .filter(|(_, (same, all))| same * 2 >= *all)
        .map(|(folder, _)| folder)
        .collect()
}

pub(crate) fn groups(paths: &[String]) -> Vec<String> {
    let split: Vec<Vec<&str>> = paths.iter().map(|path| segments(path)).collect();
    let alike = alike_folders(&split);
    let parents: Vec<String> = split
        .iter()
        .map(|parts| {
            let mut shape = String::new();
            for (index, part) in parts.iter().enumerate().take(parts.len().saturating_sub(1)) {
                let repeated = parts
                    .get(..=index)
                    .is_some_and(|folder| alike.contains(folder));
                shape.push('/');
                shape.push_str(if repeated || variable(part) {
                    "*"
                } else {
                    part
                });
            }
            shape
        })
        .collect();
    let mut leaves: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for (parent, parts) in parents.iter().zip(&split) {
        if let Some(leaf) = parts.last() {
            _ = leaves.entry(parent).or_default().insert(leaf);
        }
    }
    parents
        .iter()
        .zip(&split)
        .map(|(parent, parts)| {
            let Some(leaf) = parts.last() else {
                return "/".to_owned();
            };
            let needed = if parent.is_empty() {
                ROOT_SIBLINGS + 1
            } else {
                LEAF_SIBLINGS
            };
            let count = leaves.get(parent.as_str()).map_or(0, BTreeSet::len);
            if variable(leaf) || count >= needed {
                format!("{parent}/*")
            } else {
                format!("{parent}/{leaf}")
            }
        })
        .collect()
}

#[derive(Debug, Default)]
pub(crate) struct PathGlobs {
    set: GlobSet,
}

impl PathGlobs {
    pub(crate) fn new<'a>(
        patterns: impl IntoIterator<Item = &'a String>,
        option: &str,
    ) -> Result<Self> {
        let mut builder = GlobSetBuilder::new();
        for pattern in patterns {
            let rooted = if pattern.starts_with(['/', '*']) {
                pattern.clone()
            } else {
                format!("/{pattern}")
            };
            let trimmed = rooted.trim_end_matches('/');
            for form in [Some(trimmed), trimmed.strip_suffix("/**")]
                .into_iter()
                .flatten()
            {
                let glob = GlobBuilder::new(if form.is_empty() { "/" } else { form })
                    .literal_separator(true)
                    .build()
                    .map_err(|error| anyhow!("`{pattern}` in {option} is not a glob: {error}"))?;
                _ = builder.add(glob);
            }
        }
        Ok(Self {
            set: builder.build()?,
        })
    }

    pub(crate) fn matches(&self, path: &str) -> bool {
        let path = decoded(split_query(path).0);
        let path = path.trim_end_matches('/');
        self.set.is_match(if path.is_empty() { "/" } else { path })
    }
}

fn stable_rank(path: &str) -> [u8; 32] {
    Sha256::digest(key(path).as_bytes()).into()
}

fn sampled(pages: Vec<Page>, sample: usize, left_out: &mut Vec<LeftOut>) -> Vec<Page> {
    type Ranked = Vec<([u8; 32], usize)>;
    let mut by_group: BTreeMap<(usize, String), Ranked> = BTreeMap::new();
    for (index, page) in pages.iter().enumerate() {
        by_group
            .entry((page.site, page.group.clone()))
            .or_default()
            .push((stable_rank(&page.path), index));
    }
    let mut keep = BTreeSet::new();
    for ranked in by_group.values_mut() {
        ranked.sort_unstable();
        keep.extend(ranked.iter().take(sample).map(|(_, index)| *index));
    }
    pages
        .into_iter()
        .enumerate()
        .filter_map(|(index, page)| {
            if keep.contains(&index) {
                return Some(page);
            }
            left_out.push(LeftOut {
                reason: Reason::Sample,
                group: page.group,
                page: page.label,
            });
            None
        })
        .collect()
}

#[derive(Debug, Default)]
pub(crate) struct Choice {
    pub(crate) include: Vec<String>,
    pub(crate) exclude: Vec<String>,
    pub(crate) sample: Option<usize>,
}

pub(crate) fn choose(
    mut pages: Vec<Page>,
    choice: &Choice,
    left_out: &mut Vec<LeftOut>,
) -> Result<Vec<Page>> {
    let include = PathGlobs::new(&choice.include, "include")?;
    let exclude = PathGlobs::new(&choice.exclude, "exclude")?;
    let names = groups(
        &pages
            .iter()
            .map(|page| page.path.clone())
            .collect::<Vec<_>>(),
    );
    for (page, group) in pages.iter_mut().zip(names) {
        page.group = group;
    }
    pages.retain(|page| {
        let reason = if !choice.include.is_empty() && !include.matches(&page.path) {
            Reason::Include
        } else if exclude.matches(&page.path) {
            Reason::Exclude
        } else {
            return true;
        };
        left_out.push(LeftOut {
            reason,
            group: page.group.clone(),
            page: page.label.clone(),
        });
        false
    });
    Ok(match choice.sample {
        Some(sample) => sampled(pages, sample, left_out),
        None => pages,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub(crate) struct Shard {
    pub(crate) index: usize,
    pub(crate) total: usize,
}

impl std::fmt::Display for Shard {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}/{}", self.index, self.total)
    }
}

impl std::str::FromStr for Shard {
    type Err = anyhow::Error;

    fn from_str(text: &str) -> Result<Self> {
        let parsed = text
            .split_once('/')
            .and_then(|(index, total)| Some((index.parse().ok()?, total.parse().ok()?)));
        match parsed {
            Some((index, total)) if (1..=total).contains(&index) => Ok(Self { index, total }),
            _ => bail!("write a shard as INDEX/TOTAL, such as 1/4, with INDEX from 1 to TOTAL"),
        }
    }
}

pub(crate) fn shards(pages: &[Page], total: usize) -> Vec<usize> {
    let most = pages.len().div_ceil(total);
    let mut ranked: Vec<([u8; 32], usize)> = pages
        .iter()
        .enumerate()
        .map(|(position, page)| (Sha256::digest(page.label.as_bytes()).into(), position))
        .collect();
    ranked.sort_unstable();
    let mut held = vec![0_usize; total];
    let mut chosen = vec![1; pages.len()];
    for (rank, position) in ranked {
        let start = rank
            .iter()
            .fold(0, |rest, byte| (rest * 256 + usize::from(*byte)) % total);
        let free = (start..total)
            .chain(0..start)
            .find(|shard| held.get(*shard).is_some_and(|count| *count < most));
        if let Some(shard) = free
            && let Some((count, chosen)) = held.get_mut(shard).zip(chosen.get_mut(position))
        {
            *count += 1;
            *chosen = shard + 1;
        }
    }
    chosen
}

#[cfg(test)]
mod tests {
    use super::{
        Choice, LeftOut, Page, PathGlobs, Reason, Shard, choose, groups, key, read_list, shards,
    };

    fn page(path: &str) -> Page {
        Page {
            label: path.to_owned(),
            url: format!("http://127.0.0.1{path}"),
            path: path.to_owned(),
            group: String::new(),
            file: None,
            site: 0,
            name: None,
            form_factors: Vec::new(),
            budgets: None,
        }
    }

    fn grouped(paths: &[&str]) -> Vec<String> {
        let paths: Vec<String> = paths.iter().map(|path| (*path).to_owned()).collect();
        groups(&paths)
    }

    #[test]
    fn addresses_of_one_page_share_a_key() {
        for same in [
            "/docs/",
            "/docs",
            "/docs/index.html",
            "/docs/#top",
            "/do%63s//",
        ] {
            assert_eq!(key(same), "/docs", "{same}");
        }
        assert_eq!(key("/index.html"), "/", "home");
        assert_eq!(key("/a/?page=2#x"), "/a?page=2", "a query is another page");
        assert_eq!(key("/a/?"), "/a", "an empty query is not");
    }

    #[test]
    fn pages_of_one_shape_form_a_group() {
        assert_eq!(
            grouped(&["/", "/about/", "/blog/", "/blog/a/", "/blog/b/", "/docs/x/"]),
            ["/", "/about", "/blog", "/blog/*", "/blog/*", "/docs/x"]
        );
        assert_eq!(
            grouped(&["/2024/05/one/", "/2024/06/two/", "/2023/01/three/"]),
            ["/*/*/*", "/*/*/*", "/*/*/*"],
            "dates are not part of the shape"
        );
        assert_eq!(
            grouped(&["/en/docs/a", "/fr/docs/a", "/de/docs/a", "/en/docs/b"]),
            ["/*/docs/*"; 4],
            "languages share their pages"
        );
        assert_eq!(
            grouped(&[
                "/api/intro",
                "/api/x",
                "/api/y",
                "/cli/intro",
                "/cli/p",
                "/cli/q",
                "/web/intro",
                "/web/r",
                "/web/s",
            ])[0],
            "/api/*",
            "one page of the same name does not make sections alike"
        );
        let many: Vec<String> = (0..21).map(|n| format!("/post-{n}x/")).collect();
        assert!(
            groups(&many).iter().all(|group| group == "/*"),
            "a flat blog"
        );
        assert_ne!(
            groups(&many[..20])[0],
            "/*",
            "a few top pages are not alike"
        );
    }

    #[test]
    fn globs_match_with_and_without_a_trailing_slash() {
        let globs = PathGlobs::new(
            &["/blog/*".to_owned(), "docs/**".to_owned(), "/".to_owned()],
            "include",
        )
        .unwrap();
        for path in [
            "/blog/a",
            "/blog/a/",
            "/docs/",
            "/docs/x/y/",
            "/docs/x?y=1",
            "/",
        ] {
            assert!(globs.matches(path), "{path}");
        }
        for path in ["/blog/a/b/", "/blog/", "/doc/"] {
            assert!(!globs.matches(path), "{path}");
        }
        let error = PathGlobs::new(&["/a[".to_owned()], "exclude").unwrap_err();
        assert!(error.to_string().contains("`/a[` in exclude"), "{error}");
    }

    #[test]
    fn a_sample_is_stable_and_names_what_it_left_out() {
        let paths: Vec<String> = (0..30).map(|n| format!("/blog/post-{n}/")).collect();
        let pick = |paths: &[String]| {
            let mut left = Vec::new();
            let choice = Choice {
                sample: Some(3),
                ..Choice::default()
            };
            let kept = choose(
                paths.iter().map(|path| page(path)).collect(),
                &choice,
                &mut left,
            )
            .unwrap();
            let kept: Vec<String> = kept.into_iter().map(|page| page.label).collect();
            (kept, left)
        };
        let (kept, left) = pick(&paths);
        assert_eq!(kept.len(), 3, "{kept:?}");
        assert_eq!(left.len(), 27, "{left:?}");
        assert!(left.iter().all(|l| l.reason == Reason::Sample), "{left:?}");
        assert!(left.iter().all(|l| l.group == "/blog/*"), "{left:?}");
        let mut turned = paths.clone();
        turned.reverse();
        let mut again = pick(&turned).0;
        let mut kept = kept;
        again.sort();
        kept.sort();
        assert_eq!(again, kept, "the order of the sitemap does not matter");
        let fewer: Vec<String> = paths
            .iter()
            .filter(|path| kept.contains(path) || path.ends_with("7/"))
            .cloned()
            .collect();
        let mut survivors = pick(&fewer).0;
        survivors.sort();
        assert_eq!(survivors, kept, "removing other pages changes nothing");
    }

    #[test]
    fn include_and_exclude_say_what_they_dropped() {
        let mut left = Vec::new();
        let choice = Choice {
            include: vec!["/docs/**".to_owned()],
            exclude: vec!["/docs/old/*".to_owned()],
            sample: None,
        };
        let kept = choose(
            vec![page("/"), page("/docs/a/"), page("/docs/old/b/")],
            &choice,
            &mut left,
        )
        .unwrap();
        assert_eq!(kept.len(), 1, "{kept:?}");
        assert_eq!(
            left,
            [
                LeftOut {
                    reason: Reason::Include,
                    group: "/".to_owned(),
                    page: "/".to_owned()
                },
                LeftOut {
                    reason: Reason::Exclude,
                    group: "/docs/old/b".to_owned(),
                    page: "/docs/old/b/".to_owned()
                },
            ]
        );
    }

    #[test]
    fn lists_of_urls_are_json_or_lines() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("urls");
        std::fs::write(
            &path,
            "\u{feff}# main pages\n/a/\n\n  https://a.test/b/  \n",
        )
        .unwrap();
        let urls = |list: Vec<super::ListedPage>| -> Vec<String> {
            list.into_iter().map(|page| page.url).collect()
        };
        assert_eq!(
            urls(read_list(&path, "urls").unwrap()),
            ["/a/", "https://a.test/b/"]
        );
        std::fs::write(
            &path,
            r#"["/a/", {"url": "/b/", "name": "B", "form-factors": ["desktop"], "budgets": {"performance": 0.5}}]"#,
        )
        .unwrap();
        let list = read_list(&path, "urls").unwrap();
        assert_eq!(list[1].name.as_deref(), Some("B"));
        assert_eq!(list[1].budgets.as_ref().unwrap().performance, Some(0.5));
        for (text, expected) in [
            (
                r#"["/a/", {"path": "/b/"}]"#,
                "entry 2: unknown field `path`",
            ),
            ("[1]", "entry 1"),
            (r#"[{"url": "/", "budgets": {"seo": 90}}]"#, "entry 1"),
            ("[", "not valid JSON"),
        ] {
            std::fs::write(&path, text).unwrap();
            let error = format!("{:#}", read_list(&path, "urls").unwrap_err());
            assert!(error.contains(expected), "{text}: {error}");
        }
    }

    #[test]
    fn shards_hold_every_page_once_and_stay_when_a_page_is_added() {
        let pages =
            |count: usize| -> Vec<Page> { (0..count).map(|n| page(&format!("/{n}/"))).collect() };
        let before = shards(&pages(1000), 4);
        for shard in 1..=4 {
            assert_eq!(before.iter().filter(|held| **held == shard).count(), 250);
        }
        let after = shards(&pages(1001), 4);
        let moved = before.iter().zip(&after).filter(|(a, b)| a != b).count();
        assert!(moved < 50, "{moved} pages moved");
        assert_eq!(shards(&pages(2), 4).len(), 2, "fewer pages than shards");
        assert_eq!(shards(&[], 4), [0_usize; 0]);
        for wrong in ["0/4", "5/4", "1", "a/b", "1/0"] {
            assert!(wrong.parse::<Shard>().is_err(), "{wrong}");
        }
    }
}
