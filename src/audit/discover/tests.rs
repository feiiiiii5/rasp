use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use url::Url;

use super::{Found, Kindred, MISSING, Request, Target, UNLISTED, discover};
use crate::audit::config::{AuditConfig, WebConfig};
use crate::audit::live::Headers;
use crate::audit::pages::Reason;

fn folder(files: &[(&str, &str)]) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    for (name, text) in files {
        let path = root.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    (dir, root)
}

fn web(toml: &str) -> WebConfig {
    toml::from_str::<AuditConfig>(&format!("[web]\n{toml}\n"))
        .unwrap()
        .web
}

fn look(root: &Path, targets: &[Target], only: &[&str], toml: &str) -> anyhow::Result<Found> {
    let only: Vec<String> = only.iter().map(|page| (*page).to_owned()).collect();
    discover(&Request {
        targets,
        only: &only,
        web: &web(toml),
        headers: &Headers::default(),
        root,
    })
}

fn labels(found: &Found) -> Vec<&str> {
    found.pages.iter().map(|page| page.label.as_str()).collect()
}

fn mount(found: &Found) -> &str {
    match &found.sites[0].place {
        Kindred::Folder(folder) => &folder.mount,
        Kindred::Live { .. } => panic!("not a folder"),
    }
}

fn sitemap(urls: &[&str]) -> String {
    let urls: Vec<String> = urls
        .iter()
        .map(|url| format!("<url><loc>{url}</loc></url>"))
        .collect();
    format!("<urlset>\n{}\n</urlset>", urls.join("\n"))
}

const PAGE: &str = "<!doctype html><html><head><title>a</title></head><body><p>a</p></body></html>";
const HIDDEN: &str = "<!doctype html><html><head><meta name=\"robots\" content=\"noindex\"></head><body>a</body></html>";
const AWAY: &str = "<!doctype html><html><head><meta http-equiv=\"refresh\" content=\"0; url=/b/\"></head><body></body></html>";

#[test]
fn a_folder_without_a_sitemap_gives_every_html_page() {
    let (_dir, root) = folder(&[
        ("dist/index.html", PAGE),
        ("dist/404.html", PAGE),
        ("dist/b/index.html", PAGE),
        ("dist/b/index.htm", PAGE),
        ("dist/c.html", HIDDEN),
        ("dist/old/index.html", AWAY),
        ("dist/part.html", "<li>only a piece</li>"),
        ("dist/data.json", "{}"),
    ]);
    let targets = [Target::Dir(root.join("dist"))];
    let found = look(&root, &targets, &[], "").unwrap();
    assert_eq!(labels(&found), ["/", "/b/", "/b/index.htm", "/c.html"]);
    let left: Vec<(Reason, &str)> = found
        .left_out
        .iter()
        .map(|left| (left.reason, left.page.as_str()))
        .collect();
    assert_eq!(
        left,
        [
            (Reason::ErrorPage, "/404.html"),
            (Reason::Redirect, "/old/"),
            (Reason::Fragment, "/part.html"),
        ]
    );
    assert!(
        found.mismatches.is_empty(),
        "no sitemap, nothing to compare"
    );
    assert_eq!(mount(&found), "");
}

#[test]
fn the_sitemap_of_a_folder_is_mapped_to_the_local_files() {
    let map = sitemap(&[
        "https://www.site.test/docs/",
        "https://www.site.test/docs/b",
        "https://www.site.test/docs/b/index.html#top",
        "https://www.site.test/docs/gone/",
        "https://other.test/x/",
    ]);
    let (_dir, root) = folder(&[
        (
            "dist/robots.txt",
            "Sitemap: https://www.site.test/docs/map.xml\n",
        ),
        ("dist/map.xml", &map),
        ("dist/index.html", PAGE),
        ("dist/b/index.html", PAGE),
        ("dist/forgotten/index.html", PAGE),
        ("dist/secret/index.html", HIDDEN),
        ("dist/404.html", PAGE),
    ]);
    let targets = [Target::Dir(root.join("dist"))];
    let found = look(&root, &targets, &[], "").unwrap();
    assert_eq!(labels(&found), ["/", "/b"], "one line per file");
    assert_eq!(
        mount(&found),
        "/docs",
        "the public path prefix is served too"
    );
    assert_eq!(found.sitemaps, ["dist/map.xml"]);
    let rules: Vec<(&str, &str, usize)> = found
        .mismatches
        .iter()
        .map(|found| (found.rule, found.path.as_str(), found.line))
        .collect();
    assert_eq!(
        rules,
        [
            (MISSING, "dist/map.xml", 5),
            (UNLISTED, "dist/forgotten/index.html", 1)
        ]
    );
    let reasons: Vec<Reason> = found.left_out.iter().map(|left| left.reason).collect();
    assert_eq!(
        reasons,
        [
            Reason::Missing,
            Reason::OtherSite,
            Reason::ErrorPage,
            Reason::Unlisted,
            Reason::Unindexed
        ],
        "a page that is not audited always has its reason"
    );
}

#[test]
fn pages_on_the_command_line_and_in_the_config_restrict_a_folder() {
    let (_dir, root) = folder(&[
        (
            "dist/sitemap.xml",
            &sitemap(&["https://a.test/", "https://a.test/b/"]),
        ),
        ("dist/index.html", PAGE),
        ("dist/b/index.html", PAGE),
        ("dist/c/index.html", PAGE),
    ]);
    let targets = [Target::Dir(root.join("dist"))];
    let see = |only: &[&str], toml: &str| {
        labels(&look(&root, &targets, only, toml).unwrap())
            .iter()
            .map(|label| (*label).to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(see(&["/b/"], "pages = [\"/c/\"]"), ["/b/"]);
    assert_eq!(see(&[], "pages = [\"/c/\"]"), ["/c/"]);
    assert_eq!(
        see(&[], "pages = [\"/c/\"]\nsitemap = true"),
        ["/c/", "/", "/b/"]
    );
    assert_eq!(see(&[], "sitemap = false"), ["/", "/b/", "/c/"]);
    assert_eq!(see(&[], "sitemap = \"dist/sitemap.xml\""), ["/", "/b/"]);
    let error = look(&root, &targets, &[], "sitemap = \"none.xml\"").unwrap_err();
    assert!(error.to_string().contains("none.xml"), "{error}");
}

#[test]
fn a_mount_is_read_from_the_links_when_there_is_no_sitemap() {
    let page = "<!doctype html><html><head><link rel=\"stylesheet\" href=\"/base/a.css\"><script src=\"/base/js/a.js\"></script></head><body>a</body></html>";
    let (_dir, root) = folder(&[
        ("out/index.html", page),
        ("out/a.css", ""),
        ("out/js/a.js", ""),
    ]);
    let found = look(&root, &[Target::Dir(root.join("out"))], &[], "").unwrap();
    assert_eq!(mount(&found), "/base");
}

#[test]
fn a_file_outside_of_the_folder_is_not_a_mount() {
    let page = "<!doctype html><html><head><script src=\"/usr/share/mathjax/MathJax.js\"></script><link rel=\"home\" href=\"/manual/\"></head><body>a</body></html>";
    let (_dir, root) = folder(&[("out/index.html", page), ("out/a.html", page)]);
    let found = look(&root, &[Target::Dir(root.join("out"))], &[], "").unwrap();
    assert_eq!(mount(&found), "");
}

#[test]
fn urls_from_adds_pages_with_their_own_settings() {
    let (_dir, root) = folder(&[
        ("dist/index.html", PAGE),
        ("dist/b/index.html", PAGE),
        (
            "more.json",
            r#"["/", {"url": "/b/", "name": "The b page", "form-factors": ["mobile"], "budgets": {"seo": 1}}, "/app?tab=2"]"#,
        ),
        ("more.txt", "# more\n/b\n/app?tab=3\n"),
    ]);
    let targets = [Target::Dir(root.join("dist"))];
    let found = look(
        &root,
        &targets,
        &[],
        "urls-from = [\"more.json\", \"more.txt\"]",
    )
    .unwrap();
    assert_eq!(labels(&found), ["/", "/b/", "/app?tab=2", "/app?tab=3"]);
    assert_eq!(found.pages[1].name.as_deref(), Some("The b page"));
    assert_eq!(found.pages[1].form_factors.len(), 1);
    assert!(found.pages[1].budgets.is_some(), "own budgets");
    let error = look(&root, &targets, &[], "urls-from = [\"no.txt\"]").unwrap_err();
    assert!(error.to_string().contains("no.txt"), "{error}");
}

#[test]
fn include_exclude_and_sample_say_what_they_leave_out() {
    let mut files: Vec<(String, &str)> = (0..10)
        .map(|n| (format!("dist/blog/post-{n}/index.html"), PAGE))
        .collect();
    files.push(("dist/index.html".to_owned(), PAGE));
    files.push(("dist/drafts/index.html".to_owned(), PAGE));
    let files: Vec<(&str, &str)> = files.iter().map(|(n, t)| (n.as_str(), *t)).collect();
    let (_dir, root) = folder(&files);
    let targets = [Target::Dir(root.join("dist"))];
    let toml = "sample = 2\nexclude = [\"/drafts/**\"]";
    let found = look(&root, &targets, &[], toml).unwrap();
    assert_eq!(found.pages.len(), 3, "{:?}", labels(&found));
    assert_eq!(found.left_out.len(), 9);
    let again = look(&root, &targets, &[], toml).unwrap();
    assert_eq!(labels(&found), labels(&again), "stable");
}

type Seen = Arc<Mutex<Vec<String>>>;

fn live(routes: Vec<(&'static str, String)>) -> (Url, Seen) {
    let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let base = format!("http://{}/", server.server_addr().to_ip().unwrap());
    let seen = Seen::default();
    let log = Arc::clone(&seen);
    drop(std::thread::spawn(move || {
        for request in server.incoming_requests() {
            log.lock().unwrap().push(request.url().to_owned());
            let body = routes.iter().find(|(path, _)| *path == request.url());
            let status = if body.is_some() { 200 } else { 404 };
            let text = body.map_or_else(String::new, |(_, text)| text.clone());
            drop(request.respond(tiny_http::Response::from_string(text).with_status_code(status)));
        }
    }));
    (Url::parse(&base).unwrap(), seen)
}

#[test]
fn a_live_site_is_only_crawled_when_asked() {
    let (url, seen) = live(vec![(
        "/sitemap.xml",
        sitemap(&["https://prod.test/", "https://prod.test/b/?x=1"]),
    )]);
    let (_dir, root) = folder(&[]);
    let origin = url.as_str().trim_end_matches('/').to_owned();
    let page = Target::Url(url.join("/start/").unwrap());
    let found = look(&root, &[page], &[], "").unwrap();
    assert_eq!(labels(&found), ["/start/"]);
    assert!(
        seen.lock().unwrap().is_empty(),
        "no request without a sitemap"
    );
    let found = look(&root, &[Target::Url(url)], &[], "sitemap = true").unwrap();
    assert_eq!(labels(&found), ["/", "/b/?x=1"]);
    assert_eq!(
        found.pages[1].url,
        format!("{origin}/b/?x=1"),
        "preview host"
    );
    assert_eq!(found.sitemaps, [format!("{origin}/sitemap.xml")]);
}

#[test]
fn a_live_site_names_its_sitemaps_in_robots() {
    let index = |second: &str| {
        format!(
            "<sitemapindex><sitemap><loc>https://prod.test/maps/one.xml</loc></sitemap><sitemap><loc>https://prod.test/maps/{second}.xml</loc></sitemap></sitemapindex>"
        )
    };
    let (url, _seen) = live(vec![
        (
            "/robots.txt",
            "Sitemap: https://prod.test/maps/all.xml\n".to_owned(),
        ),
        ("/maps/all.xml", index("two")),
        ("/maps/part.xml", index("none")),
        ("/maps/one.xml", sitemap(&["https://prod.test/a/"])),
        ("/maps/two.xml", sitemap(&["https://prod.test/b/"])),
        (
            "/maps/cut.xml",
            "<urlset><url><loc>https://prod.test/a/</loc></url><url>".to_owned(),
        ),
    ]);
    let (_dir, root) = folder(&[]);
    let find = |config: &str| look(&root, &[Target::Url(url.clone())], &[], config);
    let found = find("sitemap = true").unwrap();
    assert_eq!(labels(&found), ["/", "/a/", "/b/"]);
    let origin = url.as_str().trim_end_matches('/');
    assert_eq!(
        found.notes,
        [format!(
            "read 3 sitemaps of https://prod.test from {origin} instead, the audited site"
        )]
    );
    for (name, reason) in [("part", "none.xml"), ("cut", "it ends inside <url>")] {
        let error = find(&format!("sitemap = \"/maps/{name}.xml\"")).unwrap_err();
        let shown = error.to_string();
        assert!(shown.contains("would be left out"), "{name}: {shown}");
        assert!(shown.contains(reason), "{name}: {shown}");
    }
}

#[test]
fn a_robots_file_that_names_no_usable_sitemap_is_not_passed_over() {
    let (url, _seen) = live(vec![
        (
            "/robots.txt",
            "Sitemap: http://[bad/x.xml\nSitemap: /one.xml\n".to_owned(),
        ),
        ("/one.xml", sitemap(&["https://prod.test/a/"])),
    ]);
    let (_dir, root) = folder(&[]);
    let error = look(&root, &[Target::Url(url)], &[], "sitemap = true").unwrap_err();
    assert!(error.to_string().contains("[bad/x.xml"), "{error}");
    let (_dir, root) = folder(&[
        (
            "robots.txt",
            "Sitemap: https://prod.test/gone.xml\nSitemap: https://prod.test/one.xml\n",
        ),
        ("one.xml", &sitemap(&["https://prod.test/a/"])),
        ("a/index.html", PAGE),
        ("b/index.html", PAGE),
    ]);
    let found = look(&root, &[Target::Dir(root.clone())], &[], "").unwrap();
    assert_eq!(labels(&found), ["/a/"], "the other sitemap still counts");
    assert_eq!(found.left_out[0].page, "/b/", "and what it lacks is named");
    assert_eq!(found.mismatches[0].rule, UNLISTED);
    assert!(
        found.notes.iter().any(|note| note.contains("gone.xml")),
        "{:?}",
        found.notes
    );
}

#[test]
fn an_address_in_a_sitemap_that_is_no_url_is_a_finding() {
    let map = sitemap(&["https://prod.test/a/", "http://[x/b"]);
    let (url, _seen) = live(vec![("/sitemap.xml", map.clone())]);
    let (_dir, root) = folder(&[("dist/sitemap.xml", &map), ("dist/a/index.html", PAGE)]);
    for target in [Target::Url(url), Target::Dir(root.join("dist"))] {
        let found = look(&root, &[target], &[], "sitemap = true").unwrap();
        assert_eq!(found.mismatches.len(), 1, "{:?}", found.mismatches);
        let mismatch = &found.mismatches[0];
        assert_eq!(mismatch.rule, MISSING);
        assert!(mismatch.path.ends_with("sitemap.xml"), "{mismatch:?}");
        assert!(mismatch.message.contains("http://[x/b"), "{mismatch:?}");
    }
    let (_dir, root) = folder(&[
        ("sitemap.xml", &sitemap(&["http://[x/b"])),
        ("index.html", PAGE),
    ]);
    let found = look(&root, &[Target::Dir(root.clone())], &[], "").unwrap();
    assert_eq!(found.mismatches.len(), 1, "also when no entry is good");
}

#[cfg(unix)]
#[test]
fn pages_behind_a_link_to_a_folder_are_named() {
    let (_dir, root) = folder(&[
        ("site/index.html", PAGE),
        ("other/o.html", PAGE),
        ("empty/a.txt", ""),
    ]);
    for name in ["other", "empty"] {
        let link = root.join("site").join(name);
        std::os::unix::fs::symlink(root.join(name), link).unwrap();
    }
    let found = look(&root, &[Target::Dir(root.join("site"))], &[], "").unwrap();
    assert_eq!(labels(&found), ["/"]);
    assert_eq!(found.left_out.len(), 1, "{:?}", found.left_out);
    assert_eq!(found.left_out[0].reason, Reason::Linked);
    assert_eq!(found.left_out[0].page, "/other/");
}

#[test]
fn a_page_without_optional_tags_is_a_page() {
    let (_dir, root) = folder(&[
        (
            "index.html",
            "<!doctype html>\n<meta charset=utf-8><h1>Home",
        ),
        ("a/index.html", PAGE),
        ("sitemap.xml", &sitemap(&["https://prod.test/a/"])),
    ]);
    let found = look(&root, &[Target::Dir(root.clone())], &[], "").unwrap();
    assert_eq!(labels(&found), ["/a/", "/"]);
}

#[test]
fn a_live_site_without_a_sitemap_is_an_error() {
    let (url, _seen) = live(Vec::new());
    let (_dir, root) = folder(&[]);
    let error = look(&root, &[Target::Url(url)], &[], "sitemap = true").unwrap_err();
    assert!(error.to_string().contains("--sitemap=URL"), "{error}");
}

#[test]
fn several_sites_keep_whole_urls_as_labels() {
    let (_dir, root) = folder(&[]);
    let targets = [
        Target::Url(Url::parse("https://a.test/").unwrap()),
        Target::Url(Url::parse("https://b.test/x").unwrap()),
        Target::Url(Url::parse("https://a.test/y#z").unwrap()),
    ];
    let found = look(&root, &targets, &[], "").unwrap();
    assert_eq!(
        labels(&found),
        ["https://a.test/", "https://a.test/y", "https://b.test/x"]
    );
}

#[test]
fn a_sitemap_cannot_send_the_fetcher_to_another_host() {
    let (other, asked) = live(vec![("/evil.xml", sitemap(&["https://prod.test/evil/"]))]);
    let host = other.as_str().trim_start_matches("http:").to_owned();
    let index = format!(
        "<sitemapindex><sitemap><loc>https://prod.test{host}evil.xml</loc></sitemap><sitemap><loc>/pages.xml</loc></sitemap></sitemapindex>"
    );
    let (url, _seen) = live(vec![
        ("/sitemap.xml", index),
        ("/pages.xml", sitemap(&["https://prod.test/a/"])),
    ]);
    let (_dir, root) = folder(&[]);
    let error = look(&root, &[Target::Url(url)], &[], "sitemap = true").unwrap_err();
    assert!(error.to_string().contains("evil.xml"), "{error}");
    assert!(
        asked.lock().unwrap().is_empty(),
        "no request to the other host"
    );
}

#[test]
fn several_folders_keep_their_name_in_the_label() {
    let page = "<!doctype html><title>x</title>";
    let (_dir, root) = folder(&[("a/index.html", page), ("b/index.html", page)]);
    let targets = [Target::Dir(root.join("a")), Target::Dir(root.join("b"))];
    let found = look(&root, &targets, &[], "").unwrap();
    assert_eq!(labels(&found), ["a/", "b/"]);
}

#[test]
fn a_folder_says_why_its_sitemaps_gave_no_pages() {
    let index =
        "<sitemapindex><sitemap><loc>https://prod.test/none.xml</loc></sitemap></sitemapindex>";
    let (_dir, root) = folder(&[
        ("index.html", "<!doctype html><title>x</title>"),
        ("sitemap.xml", index),
    ]);
    let found = look(&root, &[Target::Dir(root.clone())], &[], "").unwrap();
    assert!(found.notes[0].contains("none.xml"), "{:?}", found.notes);
}
