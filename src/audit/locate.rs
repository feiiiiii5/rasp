use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use aho_corasick::AhoCorasick;

use super::discover::{Folder, relative};
use super::markup::{self, Tag};
use super::problem::{Place, Source};
use super::summary::Shared;

const LARGEST: u64 = 1024 * 1024;
const SHORTEST: usize = 6;
const KINDS: [&str; 34] = [
    "astro", "css", "ejs", "erb", "go", "haml", "hbs", "heex", "htm", "html", "j2", "jade",
    "jinja", "jinja2", "js", "json", "jsx", "leaf", "less", "liquid", "md", "mdx", "mjs",
    "mustache", "njk", "php", "pug", "rst", "scss", "svelte", "tmpl", "ts", "tsx", "vue",
];

#[derive(Debug, Clone)]
pub(crate) struct Home {
    pub(crate) folder: Folder,
    pub(crate) page: Option<PathBuf>,
}

fn fits(wanted: &Tag, built: &Tag) -> bool {
    wanted.attributes.iter().all(|(name, value)| {
        let cut = value.split('…').next().unwrap_or(value);
        built.get(name).is_some_and(|given| {
            if cut.len() == value.len() {
                given == value
            } else {
                given.starts_with(cut)
            }
        })
    })
}

fn line_of(source: &str, element: &str) -> Option<usize> {
    let wanted = markup::tag(element)?;
    if wanted.attributes.is_empty() && !matches!(wanted.name.as_str(), "html" | "head" | "body") {
        return None;
    }
    markup::tags(source, &|name| name == wanted.name)
        .into_iter()
        .find(|built| fits(&wanted, built))
        .map(|built| built.line)
}

fn built(place: &Place, home: &Home, root: &Path) -> Option<Source> {
    if let Some(element) = &place.element {
        let file = home.page.as_ref()?;
        let bytes = std::fs::read(file).ok()?;
        return Some(Source {
            line: line_of(&String::from_utf8_lossy(&bytes), element)?,
            file: relative(file, root),
        });
    }
    let file = home.folder.file(place.resource.as_deref()?)?;
    Some(Source {
        file: relative(&file, root),
        line: 1,
    })
}

fn needles(place: &Place) -> Vec<String> {
    let mut all = Vec::new();
    if let Some(element) = &place.element {
        all.push(element.clone());
        if let Some(tag) = markup::tag(element) {
            let value = |name: &str| tag.get(name).filter(|value| !value.contains('…'));
            all.extend(value("id").map(|id| format!("\"{id}\"")));
            all.extend(
                ["src", "href"]
                    .iter()
                    .filter_map(|name| value(name))
                    .map(str::to_owned),
            );
            all.extend(
                ["class", "alt", "aria-label", "placeholder", "name"]
                    .iter()
                    .filter_map(|name| value(name))
                    .map(|value| format!("\"{value}\"")),
            );
        }
    }
    all.extend(
        place
            .resource
            .as_deref()
            .and_then(|url| url.split(['?', '#']).next())
            .and_then(|url| url.rsplit('/').next())
            .map(str::to_owned),
    );
    all.retain(|needle| needle.len() >= SHORTEST);
    all
}

fn project_files(root: &Path, skip: &[PathBuf]) -> Vec<PathBuf> {
    let skip = skip.to_vec();
    let mut files: Vec<PathBuf> = ignore::WalkBuilder::new(root)
        .filter_entry(move |entry| {
            entry.file_name() != "node_modules" && !skip.iter().any(|folder| entry.path() == folder)
        })
        .build()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_some_and(|kind| !kind.is_dir()))
        .filter(|entry| {
            entry
                .path()
                .extension()
                .is_some_and(|kind| KINDS.iter().any(|known| kind.eq_ignore_ascii_case(known)))
        })
        .filter(|entry| entry.metadata().is_ok_and(|meta| meta.len() <= LARGEST))
        .map(ignore::DirEntry::into_path)
        .collect();
    files.sort();
    files
}

type Hits = BTreeMap<usize, Vec<(usize, usize)>>;

fn search(files: &[PathBuf], needles: &[String]) -> Hits {
    let mut hits = Hits::new();
    let Ok(finder) = AhoCorasick::new(needles) else {
        return hits;
    };
    for (file, path) in files.iter().enumerate() {
        let Ok(text) = crate::engine::read_text(path) else {
            continue;
        };
        for found in finder.find_overlapping_iter(&text) {
            let places = hits.entry(found.pattern().as_usize()).or_default();
            if places.last().is_some_and(|(last, _)| *last == file) {
                continue;
            }
            let line = text
                .as_bytes()
                .get(..found.start())
                .map_or(1, |before| memchr::memchr_iter(b'\n', before).count() + 1);
            places.push((file, line));
        }
    }
    hits
}

pub(crate) fn locate(problems: &mut [Shared], homes: &BTreeMap<String, Home>, root: &Path) {
    let mut wanted: Vec<String> = Vec::new();
    let mut asked: Vec<(usize, usize, std::ops::Range<usize>)> = Vec::new();
    for (index, problem) in problems.iter_mut().enumerate() {
        for (number, cause) in problem.causes.iter_mut().enumerate() {
            if let Some(home) = cause.examples.first().and_then(|page| homes.get(page)) {
                cause.place.built = built(&cause.place, home, root);
            }
            let start = wanted.len();
            wanted.extend(needles(&cause.place));
            asked.push((index, number, start..wanted.len()));
        }
    }
    if wanted.is_empty() {
        return;
    }
    let mut folders: Vec<PathBuf> = homes.values().map(|home| home.folder.dir.clone()).collect();
    folders.sort();
    folders.dedup();
    let files = project_files(root, &folders);
    let hits = search(&files, &wanted);
    for (index, number, range) in asked {
        let only = range
            .filter_map(|needle| hits.get(&needle))
            .find(|places| places.len() == 1)
            .and_then(|places| places.first())
            .and_then(|(file, line)| Some((files.get(*file)?, *line)));
        let cause = problems
            .get_mut(index)
            .and_then(|problem| problem.causes.get_mut(number));
        if let Some((cause, (file, line))) = cause.zip(only) {
            cause.source = Some(Source {
                file: relative(file, root),
                line,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::{Home, line_of, locate};
    use crate::audit::discover::Folder;
    use crate::audit::problem::{Place, Source};
    use crate::audit::summary::{Cause, Shared};

    #[test]
    fn a_snippet_finds_its_line_in_the_built_page() {
        let page = "<html>\n<body>\n<img src=\"/a.png\">\n<img\n class=\"wide\" src=\"/b.png\">\n";
        assert_eq!(
            line_of(page, "<img class=\"wide\" src=\"/b.png\">"),
            Some(4)
        );
        assert_eq!(line_of(page, "<img src=\"/b…\">"), Some(4), "cut snippet");
        assert_eq!(line_of(page, "<img src=\"/c.png\">"), None);
        assert_eq!(line_of(page, "<html>"), Some(1));
        assert_eq!(line_of(page, "<div>"), None, "too vague");
    }

    #[test]
    fn a_source_is_named_only_when_one_file_fits() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        for (name, text) in [
            (
                "dist/index.html",
                "<html>\n<img src=\"/hero.png\" class=\"shared-look\">\n",
            ),
            ("dist/app.js", "run()"),
            (
                "src/Hero.astro",
                "---\n---\n<img src=\"/hero.png\" class=\"shared-look\" />\n",
            ),
            ("src/Other.astro", "<p class=\"shared-look\">\n"),
        ] {
            let path = root.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        let cause = |place: Place| Cause {
            place,
            examples: vec!["/".to_owned()],
            ..Cause::default()
        };
        let mut problems = [Shared {
            causes: vec![
                cause(Place {
                    element: Some("<img src=\"/hero.png\" class=\"shared-look\">".to_owned()),
                    ..Place::default()
                }),
                cause(Place {
                    element: Some("<p class=\"shared-look\">".to_owned()),
                    ..Place::default()
                }),
                cause(Place {
                    resource: Some("/app.js?v=1".to_owned()),
                    ..Place::default()
                }),
                cause(Place {
                    element: Some("<i class=\"shared-look\">".to_owned()),
                    ..Place::default()
                }),
            ],
            ..Shared::default()
        }];
        let home = Home {
            folder: Folder {
                dir: root.join("dist"),
                mount: String::new(),
            },
            page: Some(root.join("dist/index.html")),
        };
        locate(
            &mut problems,
            &BTreeMap::from([("/".to_owned(), home)]),
            &root,
        );
        let at = |file: &str, line: usize| {
            Some(Source {
                file: file.to_owned(),
                line,
            })
        };
        let causes = &problems[0].causes;
        assert_eq!(causes[0].place.built, at("dist/index.html", 2));
        assert_eq!(causes[0].source, at("src/Hero.astro", 3));
        assert_eq!(causes[1].source, at("src/Other.astro", 1), "whole snippet");
        assert_eq!(causes[2].place.built, at("dist/app.js", 1));
        assert_eq!(causes[2].source, None);
        assert_eq!(causes[3].source, None, "a class in two files names neither");
    }
}
